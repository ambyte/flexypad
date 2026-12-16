//! ChatGPT subscription sign-in and refresh. Rig owns OAuth/PKCE; FlexyPad owns the
//! credential store and the UI prompts. Never reads the Codex CLI's credentials.

use std::sync::Arc;
use std::sync::atomic::{AtomicU64, Ordering};

use futures::channel::mpsc;
use rig::error::BoxError;
use rig::http_client::{self, Bytes, DynHttpClient, HttpClientExt, LazyBody, MultipartForm, Request, Response, StreamingResponse};
use rig::providers::auth::{DeviceCodeHandler, MemoryTokenStore, StoreLock, TokenStore};
use rig::providers::chatgpt::auth::{AuthSource, Authenticator, SignInMethod, SignInPrompt};
use rig::wasm_compat::WasmBoxedFuture;

use super::config::ProviderEntry;
use super::runtime::{self, AbortOnDrop};
use super::secrets;

/// A process has only one FlexyPad instance. Serialize OAuth reads/refreshes/deletes
/// across authenticators as well as across tabs. Never hold a blocking mutex over I/O.
static AUTH_LOCK: tokio::sync::Mutex<()> = tokio::sync::Mutex::const_new(());
static GENERATION: AtomicU64 = AtomicU64::new(0);
/// Windows Credential Manager limits each credential blob to 2560 bytes. Passwords
/// are UTF-16; 800 Unicode scalars fit even if every scalar needs a surrogate pair.
const CHUNK_CHARS: usize = 600;

#[derive(Clone)]
pub struct SecretStore(String);

#[derive(serde::Serialize, serde::Deserialize)]
struct Manifest {
    generation: String,
    count: usize,
}

impl SecretStore {
    pub fn new(entry: &ProviderEntry) -> Self {
        Self(format!("{}/oauth", entry.secret_key()))
    }

    fn manifest(&self) -> Result<Vec<String>, String> {
        let Some(text) = secrets::get(&self.0)? else {
            return Ok(Vec::new());
        };
        let manifest: Manifest = serde_json::from_str(&text).map_err(|error| error.to_string())?;
        if manifest.count == 0
            || manifest.count > 1024
            || manifest.generation.is_empty()
            || !manifest
                .generation
                .bytes()
                .all(|byte| byte.is_ascii_digit() || byte == b'-')
        {
            return Err("invalid ChatGPT credential manifest".into());
        }
        Ok((0..manifest.count)
            .map(|ix| format!("{}/{}/{ix}", self.0, manifest.generation))
            .collect())
    }

    fn load_record(&self) -> Result<Option<String>, String> {
        let keys = self.manifest()?;
        if keys.is_empty() {
            return Ok(None);
        }
        let mut record = String::new();
        for key in keys {
            record.push_str(
                &secrets::get(&key)?.ok_or("incomplete ChatGPT credential; sign in again")?,
            );
        }
        Ok(Some(record))
    }

    fn save_record(&self, record: &str) -> Result<(), String> {
        let old = self.manifest()?;
        let generation = format!(
            "{}-{}-{}",
            std::time::SystemTime::now()
                .duration_since(std::time::UNIX_EPOCH)
                .unwrap_or_default()
                .as_nanos(),
            std::process::id(),
            GENERATION.fetch_add(1, Ordering::Relaxed)
        );
        let chunks = chunks(record);
        if chunks.is_empty() || chunks.len() > 1024 {
            return Err("invalid ChatGPT credential size".into());
        }
        let keys: Vec<String> = (0..chunks.len())
            .map(|ix| format!("{}/{generation}/{ix}", self.0))
            .collect();
        let written = (|| {
            for (key, chunk) in keys.iter().zip(chunks) {
                secrets::set(key, &chunk)?;
            }
            let manifest = Manifest {
                generation,
                count: keys.len(),
            };
            secrets::set(
                &self.0,
                &serde_json::to_string(&manifest).map_err(|error| error.to_string())?,
            )
        })();
        if written.is_err() {
            for key in &keys {
                secrets::delete(key).ok();
            }
        } else {
            // Commit the new manifest before retiring old chunks: a failed refresh
            // write must leave the last complete record usable.
            for key in old {
                secrets::delete(&key).ok();
            }
        }
        written
    }

    fn delete_record(&self) -> Result<(), String> {
        let keys = self.manifest()?;
        for key in keys {
            secrets::delete(&key)?;
        }
        secrets::delete(&self.0)
    }
}

fn chunks(record: &str) -> Vec<String> {
    record
        .chars()
        .collect::<Vec<_>>()
        .chunks(CHUNK_CHARS)
        .map(|chars| chars.iter().collect())
        .collect()
}

impl TokenStore for SecretStore {
    fn load<'a>(&'a self, _: &'a str) -> WasmBoxedFuture<'a, Result<Option<String>, BoxError>> {
        let store = self.clone();
        Box::pin(async move {
            tokio::task::spawn_blocking(move || store.load_record())
                .await?
                .map_err(Into::into)
        })
    }

    fn save<'a>(
        &'a self,
        _: &'a str,
        record: &'a str,
    ) -> WasmBoxedFuture<'a, Result<(), BoxError>> {
        let (store, record) = (self.clone(), record.to_owned());
        Box::pin(async move {
            tokio::task::spawn_blocking(move || store.save_record(&record))
                .await?
                .map_err(Into::into)
        })
    }

    fn delete<'a>(&'a self, _: &'a str) -> WasmBoxedFuture<'a, Result<(), BoxError>> {
        let store = self.clone();
        Box::pin(async move {
            tokio::task::spawn_blocking(move || store.delete_record())
                .await?
                .map_err(Into::into)
        })
    }

    fn lock<'a>(&'a self, _: &'a str) -> WasmBoxedFuture<'a, Result<StoreLock, BoxError>> {
        Box::pin(async { Ok(StoreLock::new(AUTH_LOCK.lock().await)) })
    }
}

pub enum SignInEvent {
    Browser(String),
    Device { url: String, code: String },
    Finished(Result<String, String>),
}

/// Stage tokens in memory. A cancelled/closed form never leaves a saved orphan account.
pub fn sign_in(device: bool) -> (AbortOnDrop, mpsc::UnboundedReceiver<SignInEvent>) {
    let (events, receiver) = mpsc::unbounded();
    let (abort, _) = runtime::spawn(async move {
        let memory = Arc::new(MemoryTokenStore::default());
        let device_events = events.clone();
        let auth = Authenticator::new(
            AuthSource::OAuth,
            memory.clone(),
            DeviceCodeHandler::new(move |prompt| {
                device_events
                    .unbounded_send(SignInEvent::Device {
                        url: prompt.verification_uri,
                        code: prompt.user_code,
                    })
                    .ok();
            }),
            false,
        );
        let result = async {
            auth.sign_in(&oauth_http()?, SignInMethod::detect(device), |prompt| {
                if let SignInPrompt::Browser(page) = prompt {
                    events
                        .unbounded_send(SignInEvent::Browser(page.authorize_url))
                        .ok();
                }
            })
            .await
            .map_err(|error| error.to_string())?;
            memory
                .load("chatgpt")
                .await
                .map_err(|error| error.to_string())?
                .ok_or_else(|| "ChatGPT sign-in returned no credential".to_string())
        }
        .await;
        events.unbounded_send(SignInEvent::Finished(result)).ok();
    });
    (abort, receiver)
}

pub async fn save(entry: &ProviderEntry, record: &str) -> Result<(), String> {
    let store = SecretStore::new(entry);
    let _held = store
        .lock("chatgpt")
        .await
        .map_err(|error| error.to_string())?;
    store
        .save("chatgpt", record)
        .await
        .map_err(|error| error.to_string())
}

pub async fn forget(entry: &ProviderEntry) -> Result<(), String> {
    let store = SecretStore::new(entry);
    let _held = store
        .lock("chatgpt")
        .await
        .map_err(|error| error.to_string())?;
    store
        .delete("chatgpt")
        .await
        .map_err(|error| error.to_string())
}

/// Codex filters its catalog by protocol compatibility, not by the embedding
/// application's version. Verified against openai/codex release rust-v0.170.0:
/// FlexyPad's 0.1.0 returns HTTP 200 with no models for the same signed-in account.
const CODEX_CLIENT_VERSION: &str = "0.170.0";

/// Codex has a subscription catalog (`models` / `slug`), not the OpenAI API's
/// `data` / `id` envelope. Protocol: openai/codex, codex-api/src/endpoint/models.rs.
pub async fn list_models(entry: &ProviderEntry) -> Result<Vec<String>, String> {
    let http = transport(entry)?;
    load_catalog(&http).await
}

async fn load_catalog(http: &impl HttpClientExt) -> Result<Vec<String>, String> {
    let request = Request::get(format!(
        "https://chatgpt.com/backend-api/codex/models?client_version={CODEX_CLIENT_VERSION}"
    ))
    .header("originator", "flexypad")
    .header(
        http::header::USER_AGENT,
        concat!("FlexyPad/", env!("CARGO_PKG_VERSION")),
    )
        .body(Bytes::new())
    .map_err(|error| error.to_string())?;
    let response = http
        .send(request)
        .await
        .map_err(|error| error.to_string())?;
    if !response.status().is_success() {
        return Err(format!(
            "ChatGPT model catalog returned {}",
            response.status()
        ));
    }
    let body = response
        .into_body()
        .await
        .map_err(|error| error.to_string())?;
    let models = parse_models(&body)?;
    if models.is_empty() {
        return Err(crate::i18n::tr("agent_settings.chatgpt_empty_catalog").to_owned());
    }
    Ok(models)
}

fn parse_models(body: &[u8]) -> Result<Vec<String>, String> {
    #[derive(serde::Deserialize)]
    struct Catalog {
        models: Vec<Model>,
    }
    #[derive(serde::Deserialize)]
    struct Model {
        slug: String,
        visibility: Option<String>,
    }
    let catalog: Catalog = serde_json::from_slice(body)
        .map_err(|error| format!("invalid ChatGPT model catalog: {error}"))?;
    let mut models: Vec<String> = catalog
        .models
        .into_iter()
        .filter(|model| {
            model
                .visibility
                .as_deref()
                .is_none_or(|visibility| visibility == "list")
        })
        .map(|model| model.slug.trim().to_owned())
        .filter(|slug| !slug.is_empty())
        .collect();
    models.sort_unstable();
    models.dedup();
    Ok(models)
}

/// A dedicated transport for ChatGPT's fixed host. Every HTTP request (including
/// later agent turns) resolves a fresh credential; auth requests use the inner
/// transport to avoid recursion. No sign-in is ever started by a model request.
#[derive(Clone)]
struct SignedInHttp {
    auth: Authenticator,
    inner: DynHttpClient,
}

pub fn transport(entry: &ProviderEntry) -> Result<DynHttpClient, String> {
    Ok(DynHttpClient::new(SignedInHttp {
        auth: Authenticator::new(
            AuthSource::OAuth,
            SecretStore::new(entry),
            DeviceCodeHandler::new(|_| {}),
            false,
        ),
        inner: oauth_http()?,
    }))
}

fn oauth_http() -> Result<DynHttpClient, String> {
    static HTTP: std::sync::OnceLock<Result<DynHttpClient, String>> = std::sync::OnceLock::new();
    HTTP.get_or_init(|| {
        use rig::rig_reqwest::{ReqwestClient, reqwest};
        reqwest::Client::builder()
            .redirect(reqwest::redirect::Policy::none())
            .connect_timeout(std::time::Duration::from_secs(30))
            .build()
            .map(|client| DynHttpClient::new(ReqwestClient::from(client)))
            .map_err(|error| error.to_string())
    })
    .clone()
}

impl SignedInHttp {
    async fn authorize<T>(&self, mut request: Request<T>) -> http_client::Result<Request<T>> {
        // Do not disclose subscription credentials to a custom endpoint or redirect.
        if request.uri().scheme_str() != Some("https")
            || request.uri().host() != Some("chatgpt.com")
            || request.uri().port_u16().is_some_and(|port| port != 443)
            || !matches!(
                request.uri().path(),
                "/backend-api/codex/models" | "/backend-api/codex/responses"
            )
        {
            return Err(http_client::Error::permanent(std::io::Error::other(
                "invalid ChatGPT endpoint",
            )));
        }
        let context = self
            .auth
            .auth_context(&self.inner)
            .await
            .map_err(http_client::Error::permanent)?;
        let mut authorization: http::HeaderValue =
            format!("Bearer {}", context.api_key.expose())
                .parse()
                .map_err(http_client::Error::permanent)?;
        authorization.set_sensitive(true);
        request
            .headers_mut()
            .insert(http::header::AUTHORIZATION, authorization);
        if let Some(account) = context.account_id {
            request
                .headers_mut()
                .insert(
                    "chatgpt-account-id",
                    account
                        .parse()
                        .map_err(http_client::Error::permanent)?,
                );
        }
        Ok(request)
    }
}

impl HttpClientExt for SignedInHttp {
    fn send(
        &self,
        request: Request<Bytes>,
    ) -> impl Future<Output = http_client::Result<Response<LazyBody>>> + Send + 'static {
        let this = self.clone();
        async move { this.inner.send(this.authorize(request).await?).await }
    }

    fn send_multipart(
        &self,
        request: Request<MultipartForm>,
    ) -> impl Future<Output = http_client::Result<Response<LazyBody>>> + Send + 'static {
        let this = self.clone();
        async move {
            this.inner
                .send_multipart(this.authorize(request).await?)
                .await
        }
    }

    async fn send_streaming(&self, request: Request<Bytes>) -> http_client::Result<StreamingResponse> {
        self.inner
            .send_streaming(self.authorize(request).await?)
            .await
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::ai::config::KeySource;
    use rig::test_utils::RecordingHttpClient;

    fn entry(id: &str) -> ProviderEntry {
        ProviderEntry {
            id: id.into(),
            vendor: "chatgpt".into(),
            base_url: None,
            key: KeySource::OAuth,
        }
    }

    #[core::prelude::v1::test]
    fn long_credentials_round_trip_replace_and_delete_without_affecting_other_accounts() {
        secrets::use_mock_store();
        let first = SecretStore::new(&entry("test-oauth-chunks"));
        let second = SecretStore::new(&entry("test-oauth-other"));
        let record = "credential-🔒-token-".repeat(1000);
        first.save_record(&record).unwrap();
        second.save_record("another-account").unwrap();
        assert_eq!(
            first.load_record().unwrap().as_deref(),
            Some(record.as_str())
        );
        let old = first.manifest().unwrap();
        assert!(old.len() > 1);
        for key in &old {
            assert!(secrets::get(key).unwrap().unwrap().encode_utf16().count() * 2 <= 2560);
        }
        assert!(
            secrets::get(&first.0)
                .unwrap()
                .unwrap()
                .encode_utf16()
                .count()
                * 2
                <= 2560
        );
        first.save_record("refreshed").unwrap();
        assert!(first.save_record("").is_err());
        assert_eq!(first.load_record().unwrap().as_deref(), Some("refreshed"));
        assert!(old.iter().all(|key| secrets::get(key).unwrap().is_none()));
        first.delete_record().unwrap();
        first.delete_record().unwrap();
        assert_eq!(first.load_record().unwrap(), None);
        assert_eq!(
            second.load_record().unwrap().as_deref(),
            Some("another-account")
        );
        second.delete_record().unwrap();
    }

    #[core::prelude::v1::test]
    fn missing_chunks_fail_instead_of_returning_a_partial_token() {
        secrets::use_mock_store();
        let store = SecretStore::new(&entry("test-oauth-missing"));
        store.save_record(&"x".repeat(2000)).unwrap();
        secrets::delete(&store.manifest().unwrap()[1]).unwrap();
        assert!(store.load_record().is_err());
        store.delete_record().unwrap();
    }

    #[core::prelude::v1::test]
    fn cancelled_or_missing_sign_in_never_starts_interactive_auth_from_a_request() {
        runtime::get().block_on(async {
            let http = RecordingHttpClient::new("{}");
            let auth = Authenticator::new(
                AuthSource::OAuth,
                MemoryTokenStore::default(),
                DeviceCodeHandler::new(|_| panic!("no interactive login")),
                false,
            );
            assert!(
                auth.auth_context(&http)
                    .await
                    .unwrap_err()
                    .to_string()
                    .contains("sign-in required")
            );
            assert!(http.requests().is_empty());
        });
    }

    #[core::prelude::v1::test]
    fn signed_transport_injects_the_token_and_account_only_for_codex() {
        runtime::get().block_on(async {
            let http = RecordingHttpClient::new("{}");
            let signed = SignedInHttp {
                auth: Authenticator::new(
                    AuthSource::AccessToken {
                        access_token: "test-access".into(),
                        account_id: Some("account-1".into()),
                    },
                    MemoryTokenStore::default(),
                    DeviceCodeHandler::default(),
                    false,
                ),
                inner: DynHttpClient::new(http.clone()),
            };
            for url in [
                "https://attacker.example/backend-api/codex/responses",
                "http://chatgpt.com/backend-api/codex/responses",
                "https://chatgpt.com/v1/responses",
                "https://chatgpt.com:8443/backend-api/codex/responses",
                "https://chatgpt.com/backend-api/codex/../other",
            ] {
                assert!(
                    signed
                        .authorize(Request::get(url).body(()).unwrap())
                        .await
                        .is_err()
                );
            }
            let request = signed
                .authorize(
                    Request::post("https://chatgpt.com/backend-api/codex/responses")
                        .body("{}")
                        .unwrap(),
                )
                .await
                .unwrap();
            assert_eq!(request.headers()["authorization"], "Bearer test-access");
            assert!(request.headers()["authorization"].is_sensitive());
            assert_eq!(request.headers()["chatgpt-account-id"], "account-1");
            let response = signed
                .send(request.map(|body| Bytes::from(body.as_bytes())))
                .await
                .unwrap();
            response.into_body().await.unwrap();
            assert_eq!(http.requests().len(), 1);
        });
    }

    #[core::prelude::v1::test]
    fn expired_credentials_refresh_once_and_persist_the_rotated_token() {
        runtime::get().block_on(async {
            let memory = Arc::new(MemoryTokenStore::default());
            memory.save("chatgpt", r#"{"access_token":"expired","refresh_token":"old-refresh","expires_at":1}"#).await.unwrap();
            let access = "test.eyJleHAiOjQxMDI0NDQ4MDAsImh0dHBzOi8vYXBpLm9wZW5haS5jb20vYXV0aCI6eyJjaGF0Z3B0X2FjY291bnRfaWQiOiJhY2N0XzEifX0.test";
            let http = RecordingHttpClient::new(serde_json::json!({"access_token":access,"refresh_token":"new-refresh"}).to_string());
            let auth = Authenticator::new(AuthSource::OAuth, memory.clone(), DeviceCodeHandler::default(), false);
            let context = auth.auth_context(&http).await.unwrap();
            assert_eq!(context.api_key.expose(), access);
            assert_eq!(context.account_id.as_deref(), Some("acct_1"));
            auth.auth_context(&http).await.unwrap();
            assert_eq!(http.requests().len(), 1);
            let saved: serde_json::Value = serde_json::from_str(&memory.load("chatgpt").await.unwrap().unwrap()).unwrap();
            assert_eq!(saved["refresh_token"], "new-refresh");
        });
    }

    #[core::prelude::v1::test]
    fn subscription_catalog_uses_slugs_not_openai_api_ids() {
        let models = parse_models(br#"{"models":[{"slug":"z-model","visibility":"list"},{"slug":"hidden","visibility":"hide"},{"slug":"a-model"},{"slug":"z-model"},{"slug":" "}]}"#).unwrap();
        assert_eq!(models, ["a-model", "z-model"]);
        assert!(parse_models(br#"{"data":[{"id":"not-a-subscription-model"}]}"#).is_err());
        assert!(parse_models(br#"{"models":[{}]}"#).is_err());
    }

    #[core::prelude::v1::test]
    fn catalog_request_uses_codex_compatibility_version_and_keeps_app_identity() {
        runtime::get().block_on(async {
            let http = RecordingHttpClient::new(
                r#"{"models":[{"slug":"available-model","visibility":"list"}]}"#,
            );
            let signed = SignedInHttp {
                auth: Authenticator::new(
                    AuthSource::AccessToken {
                        access_token: "test-access".into(),
                        account_id: Some("test-account".into()),
                    },
                    MemoryTokenStore::default(),
                    DeviceCodeHandler::default(),
                    false,
                ),
                inner: DynHttpClient::new(http.clone()),
            };
            assert_eq!(load_catalog(&signed).await.unwrap(), ["available-model"]);
            let requests = http.requests();
            assert_eq!(requests.len(), 1);
            let request = &requests[0];
            assert_eq!(
                request.uri,
                "https://chatgpt.com/backend-api/codex/models?client_version=0.170.0"
            );
            assert_eq!(
                request.headers[http::header::USER_AGENT],
                concat!("FlexyPad/", env!("CARGO_PKG_VERSION"))
            );
            assert_eq!(request.headers["originator"], "flexypad");
            assert_eq!(
                request.headers[http::header::AUTHORIZATION],
                "Bearer test-access"
            );
            assert_eq!(request.headers["chatgpt-account-id"], "test-account");
        });
    }

    #[core::prelude::v1::test]
    fn empty_catalog_is_reported_instead_of_silently_showing_a_blank_list() {
        runtime::get().block_on(async {
            for body in [
                r#"{"models":[]}"#,
                r#"{"models":[{"slug":"hidden","visibility":"hide"}]}"#,
            ] {
                let http = RecordingHttpClient::new(body);
                assert_eq!(
                    load_catalog(&http).await.unwrap_err(),
                    crate::i18n::tr("agent_settings.chatgpt_empty_catalog")
                );
            }
        });
    }

    #[core::prelude::v1::test]
    fn oauth_settings_round_trip_without_credentials() {
        let entry = entry("test-oauth-settings");
        let text = serde_json::to_string(&entry).unwrap();
        assert_eq!(serde_json::from_str::<ProviderEntry>(&text).unwrap(), entry);
        assert!(!text.contains("access_token"));
        assert!(!text.contains("refresh_token"));
        assert_eq!(entry.key.resolve(&entry.secret_key()).unwrap(), None);
    }

    #[core::prelude::v1::test]
    fn invalid_refresh_requires_explicit_sign_in_without_prompting() {
        runtime::get().block_on(async {
            let memory = MemoryTokenStore::default();
            memory
                .save(
                    "chatgpt",
                    r#"{"access_token":"expired","refresh_token":"revoked","expires_at":1}"#,
                )
                .await
                .unwrap();
            let http = RecordingHttpClient::with_error(
                http::StatusCode::BAD_REQUEST,
                r#"{"error":"invalid_grant"}"#,
            );
            let auth = Authenticator::new(
                AuthSource::OAuth,
                memory,
                DeviceCodeHandler::new(|_| panic!("requests must not sign in")),
                false,
            );
            assert!(
                auth.auth_context(&http)
                    .await
                    .unwrap_err()
                    .to_string()
                    .contains("sign-in required")
            );
            assert_eq!(http.requests().len(), 1);
        });
    }
}
