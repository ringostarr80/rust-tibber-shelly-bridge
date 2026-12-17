use super::error::TibberError;
use super::types::{PriceResolution, TibberResponse};
use crate::http::{self, REQUEST_TIMEOUT};
use reqwest::redirect::Policy;

pub struct TibberClient {
    access_token: String,
    api_url: String,
    price_resolution: PriceResolution,
    client: reqwest::Client,
}

impl TibberClient {
    pub fn new(access_token: String, api_url: String, price_resolution: PriceResolution) -> Self {
        Self {
            access_token,
            api_url,
            price_resolution,
            // A redirect may lead to an unencrypted address, where anyone could forge the price
            client: reqwest::Client::builder()
                .redirect(Policy::none())
                .timeout(REQUEST_TIMEOUT)
                .build()
                .expect("failed to build HTTP client"),
        }
    }

    pub async fn get_current_price(&self) -> Result<(f64, String), TibberError> {
        let query = r#"query($resolution: PriceInfoResolution!) {
  viewer {
    homes {
      currentSubscription{
        priceInfo(resolution: $resolution) {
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
            "query": query,
            "variables": { "resolution": self.price_resolution }
        });

        let response = self
            .client
            .post(&self.api_url)
            .bearer_auth(&self.access_token)
            .json(&body)
            .send()
            .await?;

        // Not covered by error_for_status, which only reports 4xx and 5xx
        if response.status().is_redirection() {
            return Err(TibberError::Redirected(response.status()));
        }

        let status_error = response.error_for_status_ref().err();
        let body = response.text().await?;

        let price = serde_json::from_str::<TibberResponse>(&body)
            .map_err(TibberError::from)
            .and_then(|response| response.get_price());

        match (price, status_error) {
            // The message names the cause, the status alone does not
            (Err(TibberError::ApiError { message, permanent }), status_error) => {
                Err(TibberError::ApiError {
                    message,
                    permanent: permanent || status_error.as_ref().is_some_and(http::is_permanent),
                })
            }
            (_, Some(status_error)) => Err(status_error.into()),
            (price, None) => price,
        }
    }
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

    const PRICE: &str = r#"{"data":{"viewer":{"homes":[{"currentSubscription":{"priceInfo":{"current":{"total":0.2866,"currency":"EUR"}}}}]}}}"#;

    fn client(url: String) -> TibberClient {
        TibberClient::new("token".to_string(), url, PriceResolution::QuarterHourly)
    }

    async fn price_from_answer(status: &str, body: &str) -> Result<(f64, String), TibberError> {
        let (url, _) = serve(status, body);

        client(url).get_current_price().await
    }

    #[tokio::test]
    async fn asks_for_price_in_configured_resolution() {
        let (url, request) = serve("200 OK", PRICE);

        client(url).get_current_price().await.unwrap();

        // The server reads until the client closes the connection, so do not block the client
        let request = spawn_blocking(|| request.join().unwrap()).await.unwrap();
        assert!(request.contains("priceInfo(resolution: $resolution)"));
        assert!(request.contains(r#""variables":{"resolution":"QUARTER_HOURLY"}"#));
    }

    #[tokio::test]
    async fn sends_token_and_content_type_once() {
        let (url, request) = serve("200 OK", PRICE);

        client(url).get_current_price().await.unwrap();

        let request = spawn_blocking(|| request.join().unwrap()).await.unwrap();
        let headers = request.to_lowercase();
        assert_eq!(headers.matches("\r\ncontent-type:").count(), 1);
        assert!(headers.contains("\r\ncontent-type: application/json\r\n"));
        assert_eq!(headers.matches("\r\nauthorization:").count(), 1);
        assert!(request.contains(": Bearer token\r\n"));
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
    async fn does_not_follow_redirect() {
        for status in [
            "301 Moved Permanently",
            "302 Found",
            "303 See Other",
            "307 Temporary Redirect",
            "308 Permanent Redirect",
        ] {
            let (target, _) = serve("200 OK", PRICE);
            let redirect = format!("{status}\r\nLocation: {target}");

            let error = price_from_answer(&redirect, "").await.unwrap_err();

            assert_eq!(
                with_causes(&error),
                format!("Tibber API answered with a redirect ({status}), which is not followed")
            );
            assert!(!error.is_permanent(), "{status}");
        }
    }

    #[tokio::test]
    async fn rejects_price_from_redirect_without_target() {
        let error = price_from_answer("302 Found", PRICE).await.unwrap_err();

        assert_eq!(
            with_causes(&error),
            "Tibber API answered with a redirect (302 Found), which is not followed"
        );
    }

    #[tokio::test]
    async fn prefers_message_from_tibber_over_http_status() {
        let body = r#"{"errors":[{"message":"Cannot query field"}]}"#;

        let result = price_from_answer("400 Bad Request", body).await;

        assert!(
            matches!(result, Err(TibberError::ApiError { message, .. }) if message == "Cannot query field")
        );
    }

    #[tokio::test]
    async fn names_cause_of_failed_request_once() {
        let error = client("http://127.0.0.1:1".to_string())
            .get_current_price()
            .await
            .unwrap_err();

        let message = with_causes(&error);

        assert!(message.contains("Connection refused"), "{message}");
        assert_eq!(message.matches("error sending request").count(), 1);
    }

    #[tokio::test]
    async fn names_cause_of_unreadable_answer_once() {
        let error = price_from_answer("200 OK", "<html></html>")
            .await
            .unwrap_err();

        assert_eq!(
            with_causes(&error),
            "JSON parsing failed: expected value at line 1 column 1"
        );
    }

    const MESSAGE: &str = r#"{"errors":[{"message":"some error"}]}"#;

    #[tokio::test]
    async fn rejected_request_is_permanent() {
        for status in ["400 Bad Request", "401 Unauthorized", "404 Not Found"] {
            for body in ["", MESSAGE] {
                let error = price_from_answer(status, body).await.unwrap_err();

                assert!(error.is_permanent(), "{status} {body}");
            }
        }
    }

    #[tokio::test]
    async fn temporary_http_status_is_not_permanent() {
        for status in [
            "408 Request Timeout",
            "429 Too Many Requests",
            "500 Internal Server Error",
            "503 Service Unavailable",
        ] {
            for body in ["", MESSAGE] {
                let error = price_from_answer(status, body).await.unwrap_err();

                assert!(!error.is_permanent(), "{status} {body}");
            }
        }
    }

    #[tokio::test]
    async fn invalid_url_is_permanent() {
        let result = client("api.tibber.com".to_string())
            .get_current_price()
            .await;

        assert!(result.unwrap_err().is_permanent());
    }

    #[tokio::test]
    async fn unreachable_server_is_not_permanent() {
        let result = client("http://127.0.0.1:1".to_string())
            .get_current_price()
            .await;

        assert!(!result.unwrap_err().is_permanent());
    }

    #[tokio::test(start_paused = true)]
    async fn gives_up_when_server_does_not_answer() {
        let silent_server = TcpListener::bind("127.0.0.1:0").unwrap();
        let url = format!("http://{}", silent_server.local_addr().unwrap());

        let result = timeout(Duration::from_secs(60), client(url).get_current_price())
            .await
            .expect("request is still waiting for an answer");

        assert!(matches!(result, Err(TibberError::RequestFailed(e)) if e.is_timeout()));
    }
}
