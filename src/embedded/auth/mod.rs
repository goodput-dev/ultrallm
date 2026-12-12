//! Sign-in and token refresh for subscription providers (ChatGPT, GitHub
//! Copilot, SuperGrok). These are standalone library functions the host calls;
//! the host owns token storage and hands ready access tokens to the providers
//! in [`crate::providers::chatgpt`], [`crate::providers::copilot`] and
//! [`crate::providers::supergrok`].
//!
//! - [`oauth`]: browser authorization-code + PKCE with a loopback callback,
//!   and refresh-token grants ([`OAuthClient`], presets
//!   [`OAuthClient::chatgpt`] / [`OAuthClient::supergrok`]).
//! - [`device`]: GitHub device flow (github.com and Enterprise).
//! - [`TokenSet`]: what every flow returns.

pub mod chatgpt;
pub mod device;
pub mod oauth;
pub mod pkce;
pub mod supergrok;
pub mod token;

pub use chatgpt::ChatGptClaims;
pub use device::{github_base_url, DeviceCode};
pub use oauth::{LoginCancel, OAuthClient, PendingLogin};
pub use pkce::Pkce;
pub use token::{decode_jwt_claims_unverified, AuthError, TokenSet};
