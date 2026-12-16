use std::str::FromStr;

use serde::de::IntoDeserializer;
use serde::{Deserialize, Serialize};
use serde_json::Value;

use super::error::TibberError;

#[derive(Debug, Clone, Copy, Default, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "SCREAMING_SNAKE_CASE")]
pub enum PriceResolution {
    #[default]
    Hourly,
    QuarterHourly,
}

impl FromStr for PriceResolution {
    type Err = serde::de::value::Error;

    fn from_str(value: &str) -> Result<Self, Self::Err> {
        Self::deserialize(value.into_deserializer())
    }
}

#[derive(Debug, Deserialize)]
pub struct Price {
    pub total: Option<f64>,
    pub currency: String,
}

#[derive(Debug, Deserialize)]
pub struct PriceInfo {
    pub current: Option<Price>,
}

#[derive(Debug, Deserialize)]
pub struct CurrentSubscription {
    #[serde(rename = "priceInfo")]
    pub price_info: Option<PriceInfo>,
}

#[derive(Debug, Deserialize)]
pub struct Home {
    #[serde(rename = "currentSubscription")]
    pub current_subscription: Option<CurrentSubscription>,
}

#[derive(Debug, Deserialize)]
pub struct Viewer {
    pub homes: Vec<Home>,
}

#[derive(Debug, Deserialize)]
pub struct TibberData {
    pub viewer: Viewer,
}

#[derive(Debug, Deserialize)]
pub struct GraphQlError {
    pub message: Option<String>,
    // GraphQL does not define the content, so an unexpected one must not make the answer unreadable
    #[serde(default)]
    pub extensions: Value,
}

impl GraphQlError {
    fn is_permanent(&self) -> bool {
        self.extensions["code"] == "UNAUTHENTICATED"
    }
}

#[derive(Debug, Deserialize)]
pub struct TibberResponse {
    pub data: Option<TibberData>,
    pub errors: Option<Vec<GraphQlError>>,
}

impl TibberResponse {
    pub fn get_price(&self) -> Result<(f64, String), TibberError> {
        let homes = match &self.data {
            Some(data) => data.viewer.homes.as_slice(),
            None => &[],
        };

        let price = homes.iter().find_map(|home| {
            let subscription = home.current_subscription.as_ref()?;
            let price = subscription.price_info.as_ref()?.current.as_ref()?;

            Some((price.total?, price.currency.clone()))
        });

        price.ok_or_else(|| {
            let errors = self.errors.iter().flatten();
            let messages: Vec<_> = errors.filter_map(|e| e.message.as_deref()).collect();

            if !messages.is_empty() {
                TibberError::ApiError {
                    message: messages.join("; "),
                    permanent: self.errors.iter().flatten().any(GraphQlError::is_permanent),
                }
            } else if homes.is_empty() {
                TibberError::NoHomesFound
            } else {
                TibberError::NoPriceFound
            }
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::retry::RetryError;
    use serde_json::json;

    #[test]
    fn reads_resolution_from_setting() {
        assert_eq!("HOURLY".parse(), Ok(PriceResolution::Hourly));
        assert_eq!("QUARTER_HOURLY".parse(), Ok(PriceResolution::QuarterHourly));
    }

    #[test]
    fn rejects_unknown_resolution() {
        let error = "quarterly".parse::<PriceResolution>().unwrap_err();

        assert_eq!(
            error.to_string(),
            "unknown variant `quarterly`, expected `HOURLY` or `QUARTER_HOURLY`"
        );
    }

    #[test]
    fn uses_hourly_prices_by_default() {
        assert_eq!(PriceResolution::default(), PriceResolution::Hourly);
    }

    fn response(homes: Value) -> TibberResponse {
        serde_json::from_value(json!({ "data": { "viewer": { "homes": homes } } })).unwrap()
    }

    fn home(current: Value) -> Value {
        json!({ "currentSubscription": { "priceInfo": { "current": current } } })
    }

    fn price(homes: Value) -> (f64, String) {
        response(homes).get_price().unwrap()
    }

    #[test]
    fn reads_price_of_single_home() {
        let homes = json!([home(json!({ "total": 0.2866, "currency": "EUR" }))]);

        assert_eq!(price(homes), (0.2866, "EUR".to_string()));
    }

    #[test]
    fn reads_price_in_other_currency() {
        let homes = json!([home(json!({ "total": 1.25, "currency": "SEK" }))]);

        assert_eq!(price(homes), (1.25, "SEK".to_string()));
    }

    #[test]
    fn skips_home_without_subscription() {
        let homes = json!([
            { "currentSubscription": null },
            home(json!({ "total": 0.2866, "currency": "EUR" })),
        ]);

        assert_eq!(price(homes), (0.2866, "EUR".to_string()));
    }

    #[test]
    fn skips_home_without_price_info() {
        let homes = json!([
            { "currentSubscription": { "priceInfo": null } },
            home(json!({ "total": 0.2866, "currency": "EUR" })),
        ]);

        assert_eq!(price(homes), (0.2866, "EUR".to_string()));
    }

    #[test]
    fn skips_home_without_current_price() {
        let homes = json!([
            home(Value::Null),
            home(json!({ "total": 0.2866, "currency": "EUR" })),
        ]);

        assert_eq!(price(homes), (0.2866, "EUR".to_string()));
    }

    #[test]
    fn skips_home_without_total() {
        let homes = json!([
            home(json!({ "total": null, "currency": "EUR" })),
            home(json!({ "total": 0.2866, "currency": "EUR" })),
        ]);

        assert_eq!(price(homes), (0.2866, "EUR".to_string()));
    }

    #[test]
    fn fails_when_no_home_has_a_price() {
        let homes = json!([{ "currentSubscription": null }, home(Value::Null)]);

        let result = response(homes).get_price();

        assert!(matches!(result, Err(TibberError::NoPriceFound)));
    }

    #[test]
    fn fails_when_there_are_no_homes() {
        let result = response(json!([])).get_price();

        assert!(matches!(result, Err(TibberError::NoHomesFound)));
    }

    fn error_message(response: Value) -> String {
        let response: TibberResponse = serde_json::from_value(response).unwrap();

        response.get_price().unwrap_err().to_string()
    }

    #[test]
    fn reports_error_when_data_is_null() {
        let response = json!({
            "errors": [{
                "message": "invalid token",
                "locations": [{ "line": 1, "column": 3 }],
                "path": ["viewer"],
                "extensions": { "code": "UNAUTHENTICATED" },
            }],
            "data": null,
        });

        assert_eq!(error_message(response), "Tibber API error: invalid token");
    }

    #[test]
    fn reports_all_errors_when_data_is_missing() {
        let response = json!({ "errors": [{ "message": "first" }, { "message": "second" }] });

        assert_eq!(error_message(response), "Tibber API error: first; second");
    }

    #[test]
    fn reports_error_when_no_home_has_a_price() {
        let response = json!({
            "errors": [{ "message": "price unavailable" }],
            "data": { "viewer": { "homes": [{ "currentSubscription": null }] } },
        });

        assert_eq!(
            error_message(response),
            "Tibber API error: price unavailable"
        );
    }

    fn is_permanent(error: Value) -> bool {
        let response: TibberResponse =
            serde_json::from_value(json!({ "errors": [error] })).unwrap();

        response.get_price().unwrap_err().is_permanent()
    }

    #[test]
    fn invalid_token_is_permanent() {
        assert!(is_permanent(json!({
            "message": "invalid token",
            "extensions": { "code": "UNAUTHENTICATED" },
        })));
    }

    #[test]
    fn other_error_is_not_permanent() {
        for extensions in [
            Value::Null,
            json!({}),
            json!({ "code": null }),
            json!({ "code": 500 }),
            json!({ "code": "INTERNAL_SERVER_ERROR" }),
        ] {
            let error = json!({ "message": "some error", "extensions": extensions });

            assert!(!is_permanent(error.clone()), "{error}");
        }
    }

    #[test]
    fn reads_price_despite_errors() {
        let response: TibberResponse = serde_json::from_value(json!({
            "errors": [{ "message": "price unavailable" }],
            "data": { "viewer": { "homes": [
                { "currentSubscription": null },
                home(json!({ "total": 0.2866, "currency": "EUR" })),
            ] } },
        }))
        .unwrap();

        assert_eq!(response.get_price().unwrap(), (0.2866, "EUR".to_string()));
    }

    fn price_with_errors(errors: Value) -> (f64, String) {
        let homes = json!([home(json!({ "total": 0.2866, "currency": "EUR" }))]);
        let response = json!({ "errors": errors, "data": { "viewer": { "homes": homes } } });
        let response: TibberResponse = serde_json::from_value(response).unwrap();

        response.get_price().unwrap()
    }

    #[test]
    fn reads_price_when_errors_are_null() {
        let price = price_with_errors(Value::Null);

        assert_eq!(price, (0.2866, "EUR".to_string()));
    }

    #[test]
    fn reads_price_despite_errors_without_message() {
        let price = price_with_errors(json!([{}, { "message": null }]));

        assert_eq!(price, (0.2866, "EUR".to_string()));
    }

    #[test]
    fn reports_only_errors_with_message() {
        let response = json!({ "errors": [{}, { "message": "first" }, { "message": null }] });

        assert_eq!(error_message(response), "Tibber API error: first");
    }
}
