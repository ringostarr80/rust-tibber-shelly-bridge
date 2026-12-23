use super::error::ShellyError;
use crate::http;

pub struct ShellyClient {
    api_token: String,
    api_url: String,
    client: reqwest::Client,
}

impl ShellyClient {
    pub fn new(api_token: String, api_url: String) -> Self {
        Self {
            api_token,
            api_url,
            client: client_builder()
                .build()
                .expect("failed to build HTTP client"),
        }
    }

    pub async fn send_price(&self, price: f64) -> Result<(), ShellyError> {
        let url = format!("{}/{}", self.api_url, self.api_token);

        // Strip the URL from errors so the API token does not end up in logs
        let response = self
            .client
            .post(&url)
            .json(&serde_json::json!({ "price": price }))
            .send()
            .await
            .and_then(reqwest::Response::error_for_status)
            .map_err(reqwest::Error::without_url)?;

        // Not covered by error_for_status, which only reports 4xx and 5xx
        if response.status().is_redirection() {
            return Err(ShellyError::Redirected(response.status()));
        }

        Ok(())
    }
}

fn client_builder() -> reqwest::ClientBuilder {
    // The API token is part of the URL, so never send it unencrypted
    http::client_builder().https_only(true)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::error::with_causes;
    use crate::http::test_server::serve;
    use crate::retry::RetryError;
    use std::net::TcpListener;
    use tokio::task::spawn_blocking;
    use tokio::time::{Duration, timeout};

    fn client(url: String) -> ShellyClient {
        ShellyClient {
            // The test server has no certificate
            client: client_builder().https_only(false).build().unwrap(),
            ..ShellyClient::new("secret".to_string(), url)
        }
    }

    async fn send_price_to_server(status: &str) -> Result<(), ShellyError> {
        let (url, _) = serve(status, "");

        client(url).send_price(0.2866).await
    }

    #[tokio::test]
    async fn sends_price_to_url_with_token() {
        let (url, request) = serve("200 OK", "");

        client(url).send_price(0.2866).await.unwrap();

        // The server reads until the client closes the connection, so do not block the client
        let request = spawn_blocking(|| request.join().unwrap()).await.unwrap();
        assert!(request.starts_with("POST /secret HTTP/1.1\r\n"));
        assert!(request.ends_with("\r\n\r\n{\"price\":0.2866}"));
    }

    #[tokio::test]
    async fn accepts_successful_answer() {
        assert!(send_price_to_server("200 OK").await.is_ok());
    }

    #[tokio::test]
    async fn does_not_follow_redirect() {
        for status in [
            "301 Moved Permanently",
            "302 Found",
            "303 See Other",
            "307 Temporary Redirect",
            "308 Permanent Redirect",
        ] {
            let (target, _) = serve("200 OK", "");
            let redirect = format!("{status}\r\nLocation: {target}/secret");

            let error = send_price_to_server(&redirect).await.unwrap_err();

            assert_eq!(
                with_causes(&error),
                format!("Shelly API answered with a redirect ({status}), which is not followed")
            );
            assert!(!error.is_permanent(), "{status}");
        }
    }

    #[tokio::test]
    async fn rejects_redirect_without_target() {
        let error = send_price_to_server("302 Found").await.unwrap_err();

        assert_eq!(
            with_causes(&error),
            "Shelly API answered with a redirect (302 Found), which is not followed"
        );
    }

    #[tokio::test]
    async fn names_cause_of_failed_request_without_token() {
        let client = ShellyClient::new("secret".to_string(), "https://127.0.0.1:1".to_string());

        let message = with_causes(&client.send_price(0.2866).await.unwrap_err());

        assert!(message.contains("Connection refused"), "{message}");
        assert!(!message.contains("secret"), "{message}");
    }

    #[tokio::test]
    async fn unencrypted_url_is_permanent() {
        let client = ShellyClient::new("token".to_string(), "http://127.0.0.1:1".to_string());

        assert!(client.send_price(0.2866).await.unwrap_err().is_permanent());
    }

    #[tokio::test]
    async fn unreachable_server_is_not_permanent() {
        let client = ShellyClient::new("token".to_string(), "https://127.0.0.1:1".to_string());

        assert!(!client.send_price(0.2866).await.unwrap_err().is_permanent());
    }

    #[tokio::test(start_paused = true)]
    async fn gives_up_when_server_does_not_answer() {
        let silent_server = TcpListener::bind("127.0.0.1:0").unwrap();
        let url = format!("https://{}", silent_server.local_addr().unwrap());
        let client = ShellyClient::new("token".to_string(), url);

        let result = timeout(Duration::from_secs(60), client.send_price(0.2866))
            .await
            .expect("request is still waiting for an answer");

        assert!(matches!(result, Err(ShellyError::RequestFailed(e)) if e.is_timeout()));
    }
}
