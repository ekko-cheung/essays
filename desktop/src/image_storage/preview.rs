use gpui_kit::{
    Result,
    http_client::{AsyncBody, HttpClient, Method, Request, Response, Url, http::HeaderValue},
};
use std::{future::Future, io, pin::Pin, time::Duration};
use tokio::runtime::Handle;

/// Supplies the HTTPS image requests made by GPUI's Markdown renderer.
pub struct PreviewHttp {
    client: reqwest::Client,
    runtime: Handle,
}

impl PreviewHttp {
    pub fn new(runtime: Handle) -> Result<Self> {
        let client = reqwest::Client::builder()
            .https_only(true)
            .timeout(Duration::from_secs(30))
            .build()?;
        Ok(Self { client, runtime })
    }
}

impl HttpClient for PreviewHttp {
    fn user_agent(&self) -> Option<&HeaderValue> {
        None
    }

    fn proxy(&self) -> Option<&Url> {
        None
    }

    fn send(
        &self,
        request: Request<AsyncBody>,
    ) -> Pin<Box<dyn Future<Output = Result<Response<AsyncBody>>> + Send>> {
        let client = self.client.clone();
        let task = self.runtime.spawn(async move {
            let url = Url::parse(&request.uri().to_string())?;
            if request.method() != Method::GET
                || url.scheme() != "https"
                || !url.username().is_empty()
                || url.password().is_some()
            {
                return Err(
                    io::Error::other("Expected an HTTPS image URL without credentials.").into(),
                );
            }
            let response = client.get(url).send().await?;
            let status = response.status();
            let builder = Response::builder().status(status);
            let body = if status.is_success() {
                response.bytes().await?.into()
            } else {
                AsyncBody::default()
            };
            Ok(builder.body(body)?)
        });
        Box::pin(async move { task.await? })
    }
}
