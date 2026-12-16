use super::error::TibberError;
use super::types::TibberResponse;
use crate::http::REQUEST_TIMEOUT;

pub struct TibberClient {
    access_token: String,
    api_url: String,
    client: reqwest::Client,
}

impl TibberClient {
    pub fn new(access_token: String, api_url: String) -> Self {
        Self {
            access_token,
            api_url,
            client: reqwest::Client::builder()
                .timeout(REQUEST_TIMEOUT)
                .build()
                .expect("failed to build HTTP client"),
        }
    }

    pub async fn get_current_price(&self) -> Result<(f64, String), TibberError> {
        let query = r#"{
  viewer {
    homes {
      currentSubscription{
        priceInfo{
          current{
            total
            currency
          }
        }
      }
    }
  }
}"#;

        let body = serde_json::json!({
            "query": query
        });

        let response = self
            .client
            .post(&self.api_url)
            .header("Authorization", format!("Bearer {}", self.access_token))
            .header("Content-Type", "application/json")
            .json(&body)
            .send()
            .await?
            .text()
            .await?;

        let tibber_response: TibberResponse = serde_json::from_str(&response)?;

        if tibber_response.data.viewer.homes.is_empty() {
            return Err(TibberError::NoHomesFound);
        }

        tibber_response.get_price()
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::net::TcpListener;
    use tokio::time::{Duration, timeout};

    #[tokio::test(start_paused = true)]
    async fn gives_up_when_server_does_not_answer() {
        let silent_server = TcpListener::bind("127.0.0.1:0").unwrap();
        let url = format!("http://{}", silent_server.local_addr().unwrap());
        let client = TibberClient::new("token".to_string(), url);

        let result = timeout(Duration::from_secs(60), client.get_current_price())
            .await
            .expect("request is still waiting for an answer");

        assert!(matches!(result, Err(TibberError::RequestFailed(e)) if e.is_timeout()));
    }
}
