//! SMS delivery for sign-in codes.
//!
//! [`LogSms`] is a development provider: it writes the code to the log and is
//! rejected in production by configuration validation. [`TwilioSms`] is the
//! real HTTP adapter. Codes are never logged by the real provider.

use async_trait::async_trait;

use chummatag_common::ApiError;
use chummatag_contracts::mask_phone;

/// Delivers a one-time sign-in code to a phone number.
#[async_trait]
pub trait SmsSender: Send + Sync {
    async fn send_code(&self, to: &str, code: &str) -> Result<(), ApiError>;
    fn provider_name(&self) -> &'static str;
}

/// Development-only provider: logs the code so a developer can sign in.
pub struct LogSms;

#[async_trait]
impl SmsSender for LogSms {
    async fn send_code(&self, to: &str, code: &str) -> Result<(), ApiError> {
        tracing::info!(
            phone = %mask_phone(to),
            otp = %code,
            "OTP issued (development SMS provider; code logged)"
        );
        Ok(())
    }

    fn provider_name(&self) -> &'static str {
        "log"
    }
}

/// Twilio Programmable Messaging adapter.
pub struct TwilioSms {
    client: reqwest::Client,
    account_sid: String,
    auth_token: String,
    from: String,
}

impl TwilioSms {
    pub fn new(
        account_sid: impl Into<String>,
        auth_token: impl Into<String>,
        from: impl Into<String>,
    ) -> Self {
        Self {
            client: reqwest::Client::builder()
                .timeout(std::time::Duration::from_secs(10))
                .build()
                .expect("http client"),
            account_sid: account_sid.into(),
            auth_token: auth_token.into(),
            from: from.into(),
        }
    }
}

#[async_trait]
impl SmsSender for TwilioSms {
    async fn send_code(&self, to: &str, code: &str) -> Result<(), ApiError> {
        let url = format!(
            "https://api.twilio.com/2010-04-01/Accounts/{}/Messages.json",
            self.account_sid
        );
        let body = format!("Your ChummaTag code is {code}. It expires in 10 minutes.");
        let resp = self
            .client
            .post(&url)
            .basic_auth(&self.account_sid, Some(&self.auth_token))
            .form(&[("To", to), ("From", self.from.as_str()), ("Body", &body)])
            .send()
            .await
            .map_err(|err| {
                tracing::warn!(error = %err, "SMS provider request failed");
                ApiError::unavailable("could not deliver the sign-in code; try again")
            })?;
        if !resp.status().is_success() {
            tracing::warn!(status = %resp.status(), "SMS provider rejected the message");
            return Err(ApiError::unavailable(
                "could not deliver the sign-in code; try again",
            ));
        }
        Ok(())
    }

    fn provider_name(&self) -> &'static str {
        "twilio"
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[tokio::test]
    async fn log_provider_accepts_a_code() {
        let sender = LogSms;
        assert_eq!(sender.provider_name(), "log");
        assert!(sender.send_code("+15550001111", "123456").await.is_ok());
    }
}
