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
            .await?;

        let status_error = response.error_for_status_ref().err();
        let body = response.text().await?;

        let price = serde_json::from_str::<TibberResponse>(&body)
            .map_err(TibberError::from)
            .and_then(|response| response.get_price());

        match (price, status_error) {
            // The message names the cause, the status alone does not
            (Err(TibberError::ApiError(message)), _) => Err(TibberError::ApiError(message)),
            (_, Some(status_error)) => Err(status_error.into()),
            (price, None) => price,
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::io::{Write, copy, sink};
    use std::net::TcpListener;
    use std::thread;
    use tokio::time::{Duration, timeout};

    const PRICE: &str = r#"{"data":{"viewer":{"homes":[{"currentSubscription":{"priceInfo":{"current":{"total":0.2866,"currency":"EUR"}}}}]}}}"#;

    async fn price_from_answer(status: &str, body: &str) -> Result<(f64, String), TibberError> {
        let server = TcpListener::bind("127.0.0.1:0").unwrap();
        let url = format!("http://{}", server.local_addr().unwrap());
        let length = body.len();
        let answer = format!("HTTP/1.1 {status}\r\nContent-Length: {length}\r\n\r\n{body}");

        thread::spawn(move || {
            let (mut stream, _) = server.accept().unwrap();
            // Wait for the request, the client rejects an answer that comes before it
            stream.peek(&mut [0]).unwrap();
            stream.write_all(answer.as_bytes()).unwrap();
            // Closing with unread data would reset the connection before the client has the answer
            copy(&mut stream, &mut sink()).unwrap();
        });

        TibberClient::new("token".to_string(), url)
            .get_current_price()
            .await
    }

    #[tokio::test]
    async fn reads_price_from_successful_answer() {
        let result = price_from_answer("200 OK", PRICE).await;

        assert_eq!(result.unwrap(), (0.2866, "EUR".to_string()));
    }

    #[tokio::test]
    async fn reports_http_status_when_answer_has_no_message() {
        let result = price_from_answer("503 Service Unavailable", "<html></html>").await;

        assert!(matches!(result, Err(TibberError::RequestFailed(e)) if e.status().unwrap() == 503));
    }

    #[tokio::test]
    async fn rejects_price_from_failed_request() {
        let result = price_from_answer("500 Internal Server Error", PRICE).await;

        assert!(matches!(result, Err(TibberError::RequestFailed(e)) if e.status().unwrap() == 500));
    }

    #[tokio::test]
    async fn prefers_message_from_tibber_over_http_status() {
        let body = r#"{"errors":[{"message":"Cannot query field"}]}"#;

        let result = price_from_answer("400 Bad Request", body).await;

        assert!(matches!(result, Err(TibberError::ApiError(m)) if m == "Cannot query field"));
    }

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
