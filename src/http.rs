//! Minimal HTTP client for GPUI: lets the Markdown preview load remote images.

use std::pin::Pin;
use std::time::Duration;

use gpui_kit::http_client::{
    self, AsyncBody, HttpClient, Request, Response, Url, http::HeaderValue,
};

/// Larger responses are refused; badges and screenshots are far below this.
const MAX_BODY: u64 = 16 * 1024 * 1024;
const TIMEOUT: Duration = Duration::from_secs(20);

type ResponseFuture =
    Pin<Box<dyn Future<Output = anyhow::Result<Response<AsyncBody>>> + Send + 'static>>;

pub struct UreqClient {
    agent: ureq::Agent,
    user_agent: HeaderValue,
}

impl UreqClient {
    pub fn new() -> Self {
        let user_agent = concat!("FlexyPad/", env!("CARGO_PKG_VERSION"));
        let agent = ureq::Agent::config_builder()
            .timeout_global(Some(TIMEOUT))
            .http_status_as_error(false)
            .user_agent(user_agent)
            .build()
            .into();
        Self {
            agent,
            user_agent: HeaderValue::from_static(user_agent),
        }
    }
}

impl HttpClient for UreqClient {
    fn user_agent(&self) -> Option<&HeaderValue> {
        Some(&self.user_agent)
    }

    fn proxy(&self) -> Option<&Url> {
        None
    }

    /// Only GET is used (image loading); the request body is ignored.
    fn send(&self, request: Request<AsyncBody>) -> ResponseFuture {
        let agent = self.agent.clone();
        let uri = request.uri().to_string();
        let (sender, receiver) = futures::channel::oneshot::channel();
        // ureq is blocking; a short-lived thread keeps GPUI's executors free.
        std::thread::spawn(move || {
            sender.send(fetch(&agent, &uri)).ok();
        });
        Box::pin(async move { receiver.await? })
    }
}

fn fetch(agent: &ureq::Agent, uri: &str) -> anyhow::Result<Response<AsyncBody>> {
    let mut response = agent.get(uri).call()?;
    let status = response.status().as_u16();
    let body = response
        .body_mut()
        .with_config()
        .limit(MAX_BODY)
        .read_to_vec()?;
    Ok(http_client::http::Response::builder()
        .status(status)
        .body(AsyncBody::from(body))?)
}
