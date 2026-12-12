//! JWT token service

use chrono::{Duration, Utc};
use jsonwebtoken::{decode, encode, Algorithm, DecodingKey, EncodingKey, Header, Validation};
use serde::{Deserialize, Serialize};
use uuid::Uuid;

use super::AuthError;

/// JWT claims structure
#[derive(Debug, Serialize, Deserialize)]
pub struct JwtClaims {
    /// Subject (user ID)
    pub sub: Uuid,
    /// Issued at
    pub iat: i64,
    /// Expiration time
    pub exp: i64,
    /// Issuer
    pub iss: String,
}

/// JWT service for token creation and verification
pub struct JwtService {
    encoding_key: EncodingKey,
    decoding_key: DecodingKey,
    token_expiry: u64,
}

impl JwtService {
    /// Create new JWT service.
    ///
    /// Fails if the secret is empty (jsonwebtoken >= 12 rejects empty HMAC keys; config
    /// validation already refuses an empty `jwt_secret`, so this is defence in depth).
    pub fn new(secret: String, token_expiry: u64) -> Result<Self, AuthError> {
        let encoding_key = EncodingKey::from_secret(secret.as_bytes())?;
        let decoding_key = DecodingKey::from_secret(secret.as_bytes())?;

        Ok(Self {
            encoding_key,
            decoding_key,
            token_expiry,
        })
    }

    /// Create JWT token for user
    pub fn create_token(&self, user_id: Uuid) -> Result<String, AuthError> {
        let now = Utc::now();
        let exp = now + Duration::seconds(self.token_expiry as i64);

        let claims = JwtClaims {
            sub: user_id,
            iat: now.timestamp(),
            exp: exp.timestamp(),
            iss: "ultrallm-proxy".to_string(),
        };

        let header = Header::new(Algorithm::HS256);
        let token = encode(&header, &claims, &self.encoding_key)?;

        Ok(token)
    }

    /// Verify JWT token and extract claims
    pub fn verify_token(&self, token: &str) -> Result<JwtClaims, AuthError> {
        let mut validation = Validation::new(Algorithm::HS256);
        validation.set_issuer(&["ultrallm-proxy"]);

        let token_data = decode::<JwtClaims>(token, &self.decoding_key, &validation)?;

        // Check if token is expired
        let now = Utc::now().timestamp();
        if token_data.claims.exp < now {
            return Err(AuthError::TokenExpired);
        }

        Ok(token_data.claims)
    }

    /// Create token with custom expiry
    pub fn create_token_with_expiry(
        &self,
        user_id: Uuid,
        expiry_seconds: u64,
    ) -> Result<String, AuthError> {
        let now = Utc::now();
        let exp = now + Duration::seconds(expiry_seconds as i64);

        let claims = JwtClaims {
            sub: user_id,
            iat: now.timestamp(),
            exp: exp.timestamp(),
            iss: "ultrallm-proxy".to_string(),
        };

        let header = Header::new(Algorithm::HS256);
        let token = encode(&header, &claims, &self.encoding_key)?;

        Ok(token)
    }

    /// Extract user ID from token (for logging purposes)
    ///
    /// SECURITY: Includes issuer validation to ensure tokens are from this system
    pub fn extract_user_id(&self, token: &str) -> Option<Uuid> {
        let mut validation = Validation::new(Algorithm::HS256);
        validation.set_issuer(&["ultrallm-proxy"]);

        match decode::<JwtClaims>(token, &self.decoding_key, &validation) {
            Ok(token_data) => Some(token_data.claims.sub),
            Err(_) => None,
        }
    }

    /// Check if token is expired
    ///
    /// SECURITY: Includes issuer validation to ensure tokens are from this system
    pub fn is_token_expired(&self, token: &str) -> bool {
        let mut validation = Validation::new(Algorithm::HS256);
        validation.set_issuer(&["ultrallm-proxy"]);

        match decode::<JwtClaims>(token, &self.decoding_key, &validation) {
            Ok(token_data) => {
                let now = Utc::now().timestamp();
                token_data.claims.exp < now
            }
            Err(_) => true,
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn create_test_service() -> JwtService {
        JwtService::new("test-secret-key-for-jwt".to_string(), 3600).unwrap()
    }

    #[test]
    fn test_create_token() {
        let service = create_test_service();
        let user_id = Uuid::new_v4();

        let token = service.create_token(user_id);
        assert!(token.is_ok());
        assert!(!token.unwrap().is_empty());
    }

    #[test]
    fn test_verify_valid_token() {
        let service = create_test_service();
        let user_id = Uuid::new_v4();

        let token = service.create_token(user_id).unwrap();
        let claims = service.verify_token(&token);

        assert!(claims.is_ok());
        let claims = claims.unwrap();
        assert_eq!(claims.sub, user_id);
        assert_eq!(claims.iss, "ultrallm-proxy");
    }

    #[test]
    fn test_verify_invalid_token() {
        let service = create_test_service();

        let result = service.verify_token("invalid-token");
        assert!(result.is_err());
    }

    #[test]
    fn test_verify_token_wrong_secret() {
        let service1 = JwtService::new("secret1".to_string(), 3600).unwrap();
        let service2 = JwtService::new("secret2".to_string(), 3600).unwrap();

        let user_id = Uuid::new_v4();
        let token = service1.create_token(user_id).unwrap();

        // Should fail verification with different secret
        let result = service2.verify_token(&token);
        assert!(result.is_err());
    }

    #[test]
    fn test_create_token_with_custom_expiry() {
        let service = create_test_service();
        let user_id = Uuid::new_v4();

        let token = service.create_token_with_expiry(user_id, 7200);
        assert!(token.is_ok());

        let claims = service.verify_token(&token.unwrap()).unwrap();
        assert_eq!(claims.sub, user_id);
    }

    #[test]
    fn test_extract_user_id() {
        let service = create_test_service();
        let user_id = Uuid::new_v4();

        let token = service.create_token(user_id).unwrap();
        let extracted = service.extract_user_id(&token);

        assert!(extracted.is_some());
        assert_eq!(extracted.unwrap(), user_id);
    }

    #[test]
    fn test_extract_user_id_invalid_token() {
        let service = create_test_service();
        let extracted = service.extract_user_id("invalid-token");
        assert!(extracted.is_none());
    }

    #[test]
    fn test_is_token_expired_fresh_token() {
        let service = create_test_service();
        let user_id = Uuid::new_v4();

        let token = service.create_token(user_id).unwrap();
        assert!(!service.is_token_expired(&token));
    }

    #[test]
    fn test_is_token_expired_invalid_token() {
        let service = create_test_service();

        // Invalid tokens should be considered expired
        assert!(service.is_token_expired("invalid-token"));
    }

    #[test]
    fn test_token_expiry_is_in_future() {
        let service = create_test_service();
        let user_id = Uuid::new_v4();

        let token = service.create_token(user_id).unwrap();
        let claims = service.verify_token(&token).unwrap();

        // Token expiry should be in the future (at least 1 hour from now)
        let now = Utc::now().timestamp();
        assert!(claims.exp > now);
        assert!(claims.exp >= now + 3500); // At least 3500 seconds (almost 1 hour)
    }

    #[test]
    fn test_token_claims_structure() {
        let service = create_test_service();
        let user_id = Uuid::new_v4();

        let token = service.create_token(user_id).unwrap();
        let claims = service.verify_token(&token).unwrap();

        // Check all required fields
        assert_eq!(claims.sub, user_id);
        assert!(claims.iat > 0);
        assert!(claims.exp > claims.iat);
        assert_eq!(claims.iss, "ultrallm-proxy");
    }

    #[test]
    fn test_multiple_tokens_different_users() {
        let service = create_test_service();
        let user1 = Uuid::new_v4();
        let user2 = Uuid::new_v4();

        let token1 = service.create_token(user1).unwrap();
        let token2 = service.create_token(user2).unwrap();

        // Tokens should be different
        assert_ne!(token1, token2);

        // Each should verify to correct user
        assert_eq!(service.verify_token(&token1).unwrap().sub, user1);
        assert_eq!(service.verify_token(&token2).unwrap().sub, user2);
    }
}
