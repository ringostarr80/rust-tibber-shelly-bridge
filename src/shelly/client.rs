use super::error::ShellyError;
use super::types::ShellyRequest;
use crate::http::REQUEST_TIMEOUT;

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
            // The API token is part of the URL, so never send it unencrypted
            client: reqwest::Client::builder()
                .https_only(true)
                .timeout(REQUEST_TIMEOUT)
                .build()
                .expect("failed to build HTTP client"),
        }
    }

    pub async fn send_price(&self, price: f64) -> Result<(), ShellyError> {
        let url = format!("{}/{}", self.api_url, self.api_token);

        let request_body = ShellyRequest { price };

        // Strip the URL from errors so the API token does not end up in logs
        self.client
            .post(&url)
            .json(&request_body)
            .send()
            .await
            .and_then(reqwest::Response::error_for_status)
            .map_err(reqwest::Error::without_url)?;

        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::error::with_causes;
    use crate::retry::RetryError;
    use std::net::TcpListener;
    use tokio::time::{Duration, timeout};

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
