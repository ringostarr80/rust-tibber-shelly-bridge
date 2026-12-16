use serde::Deserialize;

use super::error::TibberError;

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
pub struct TibberResponse {
    pub data: TibberData,
}

impl TibberResponse {
    pub fn get_price(&self) -> Result<(f64, String), TibberError> {
        self.data
            .viewer
            .homes
            .iter()
            .find_map(|home| {
                let subscription = home.current_subscription.as_ref()?;
                let price = subscription.price_info.as_ref()?.current.as_ref()?;

                Some((price.total?, price.currency.clone()))
            })
            .ok_or(TibberError::NoPriceFound)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::{Value, json};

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
}
