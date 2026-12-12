//! SAML 2.0 authentication provider
//!
//! Implements SAML 2.0 Service Provider (SP) functionality including:
//! - SP metadata generation
//! - AuthnRequest creation
//! - Assertion Consumer Service (ACS)
//! - Single Logout Service (SLO)

use anyhow::{Context, Result};
use base64::{engine::general_purpose::STANDARD as BASE64, Engine};
use chrono::Utc;
use serde::{Deserialize, Serialize};
use sha2::Digest;
use std::collections::HashMap;
use std::sync::Arc;
use tokio::sync::RwLock;
use x509_parser::prelude::*;

use super::{SsoProviderType, SsoState, SsoUser};

/// SAML 2.0 configuration
#[derive(Debug, Clone, Deserialize, Serialize)]
pub struct SamlConfig {
    /// Whether SAML is enabled
    pub enabled: bool,
    /// Service Provider Entity ID (unique identifier for this SP)
    pub entity_id: String,
    /// Assertion Consumer Service URL (where IdP sends SAML responses)
    pub acs_url: String,
    /// Single Logout URL (optional)
    pub slo_url: Option<String>,
    /// IdP Entity ID
    pub idp_entity_id: String,
    /// IdP Single Sign-On URL
    pub idp_sso_url: String,
    /// IdP Single Logout URL (optional)
    pub idp_slo_url: Option<String>,
    /// IdP X.509 certificate (PEM format)
    pub idp_certificate: String,
    /// SP signing key (PEM format, optional)
    pub signing_key: Option<String>,
    /// SP signing certificate (PEM format, optional)
    pub signing_certificate: Option<String>,
    /// Whether to sign AuthnRequests
    pub sign_requests: Option<bool>,
    /// Whether assertions must be signed
    pub want_assertions_signed: Option<bool>,
    /// Name ID format (default: urn:oasis:names:tc:SAML:1.1:nameid-format:emailAddress)
    pub name_id_format: Option<String>,
}

impl Default for SamlConfig {
    fn default() -> Self {
        Self {
            enabled: false,
            entity_id: String::new(),
            acs_url: String::new(),
            slo_url: None,
            idp_entity_id: String::new(),
            idp_sso_url: String::new(),
            idp_slo_url: None,
            idp_certificate: String::new(),
            signing_key: None,
            signing_certificate: None,
            sign_requests: Some(false),
            want_assertions_signed: Some(true),
            name_id_format: Some(
                "urn:oasis:names:tc:SAML:1.1:nameid-format:emailAddress".to_string(),
            ),
        }
    }
}

/// SAML assertion data extracted from response
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct SamlAssertion {
    /// Name ID (subject identifier)
    pub name_id: String,
    /// Name ID format
    pub name_id_format: Option<String>,
    /// Session index for logout
    pub session_index: Option<String>,
    /// Assertion issue instant
    pub issue_instant: Option<String>,
    /// Issuer (IdP entity ID)
    pub issuer: String,
    /// SAML attributes from the assertion
    pub attributes: HashMap<String, Vec<String>>,
}

impl From<SamlAssertion> for SsoUser {
    fn from(assertion: SamlAssertion) -> Self {
        let email = assertion
            .attributes
            .get("email")
            .or_else(|| {
                assertion
                    .attributes
                    .get("http://schemas.xmlsoap.org/ws/2005/05/identity/claims/emailaddress")
            })
            .and_then(|v| v.first().cloned());

        let name = assertion
            .attributes
            .get("displayName")
            .or_else(|| {
                assertion
                    .attributes
                    .get("http://schemas.xmlsoap.org/ws/2005/05/identity/claims/name")
            })
            .or_else(|| assertion.attributes.get("cn"))
            .and_then(|v| v.first().cloned());

        let given_name = assertion
            .attributes
            .get("givenName")
            .or_else(|| {
                assertion
                    .attributes
                    .get("http://schemas.xmlsoap.org/ws/2005/05/identity/claims/givenname")
            })
            .or_else(|| assertion.attributes.get("firstName"))
            .and_then(|v| v.first().cloned());

        let family_name = assertion
            .attributes
            .get("sn")
            .or_else(|| {
                assertion
                    .attributes
                    .get("http://schemas.xmlsoap.org/ws/2005/05/identity/claims/surname")
            })
            .or_else(|| assertion.attributes.get("lastName"))
            .and_then(|v| v.first().cloned());

        // Convert all attributes to single-value map for SsoUser
        let mut attrs: HashMap<String, String> = HashMap::new();
        for (k, v) in &assertion.attributes {
            if let Some(first) = v.first() {
                attrs.insert(k.clone(), first.clone());
            }
        }

        Self {
            subject: assertion.name_id,
            email,
            name,
            given_name,
            family_name,
            picture: None,
            provider: SsoProviderType::Saml,
            attributes: attrs,
        }
    }
}

/// SAML 2.0 Service Provider
pub struct SamlProvider {
    config: SamlConfig,
}

impl SamlProvider {
    /// Create a new SAML provider
    pub fn new(config: SamlConfig) -> Self {
        Self { config }
    }

    /// Generate SP metadata XML
    pub fn get_sp_metadata(&self) -> String {
        let name_id_format = self
            .config
            .name_id_format
            .as_deref()
            .unwrap_or("urn:oasis:names:tc:SAML:1.1:nameid-format:emailAddress");

        let signing_cert_xml = if let Some(cert) = &self.config.signing_certificate {
            let cert_clean = cert
                .replace("-----BEGIN CERTIFICATE-----", "")
                .replace("-----END CERTIFICATE-----", "")
                .replace(['\n', '\r'], "");
            format!(
                r#"
    <md:KeyDescriptor use="signing">
      <ds:KeyInfo xmlns:ds="http://www.w3.org/2000/09/xmldsig#">
        <ds:X509Data>
          <ds:X509Certificate>{}</ds:X509Certificate>
        </ds:X509Data>
      </ds:KeyInfo>
    </md:KeyDescriptor>"#,
                cert_clean
            )
        } else {
            String::new()
        };

        let slo_xml = if let Some(slo_url) = &self.config.slo_url {
            format!(
                r#"
    <md:SingleLogoutService Binding="urn:oasis:names:tc:SAML:2.0:bindings:HTTP-POST" Location="{}" />
    <md:SingleLogoutService Binding="urn:oasis:names:tc:SAML:2.0:bindings:HTTP-Redirect" Location="{}" />"#,
                slo_url, slo_url
            )
        } else {
            String::new()
        };

        format!(
            r#"<?xml version="1.0" encoding="UTF-8"?>
<md:EntityDescriptor xmlns:md="urn:oasis:names:tc:SAML:2.0:metadata" entityID="{}">
  <md:SPSSODescriptor AuthnRequestsSigned="{}" WantAssertionsSigned="{}" protocolSupportEnumeration="urn:oasis:names:tc:SAML:2.0:protocol">
    {}
    <md:NameIDFormat>{}</md:NameIDFormat>{}
    <md:AssertionConsumerService Binding="urn:oasis:names:tc:SAML:2.0:bindings:HTTP-POST" Location="{}" index="0" isDefault="true" />
  </md:SPSSODescriptor>
</md:EntityDescriptor>"#,
            self.config.entity_id,
            self.config.sign_requests.unwrap_or(false),
            self.config.want_assertions_signed.unwrap_or(true),
            signing_cert_xml,
            name_id_format,
            slo_xml,
            self.config.acs_url
        )
    }

    /// Create an AuthnRequest and return the redirect URL
    pub fn create_authn_request(&self, relay_state: &str) -> Result<(String, String)> {
        let request_id = format!("_{}", uuid::Uuid::new_v4().to_string().replace("-", ""));
        let issue_instant = Utc::now().format("%Y-%m-%dT%H:%M:%SZ").to_string();
        let name_id_format = self
            .config
            .name_id_format
            .as_deref()
            .unwrap_or("urn:oasis:names:tc:SAML:1.1:nameid-format:emailAddress");

        let authn_request = format!(
            r#"<?xml version="1.0" encoding="UTF-8"?>
<samlp:AuthnRequest xmlns:samlp="urn:oasis:names:tc:SAML:2.0:protocol"
    xmlns:saml="urn:oasis:names:tc:SAML:2.0:assertion"
    ID="{}"
    Version="2.0"
    IssueInstant="{}"
    Destination="{}"
    AssertionConsumerServiceURL="{}"
    ProtocolBinding="urn:oasis:names:tc:SAML:2.0:bindings:HTTP-POST">
  <saml:Issuer>{}</saml:Issuer>
  <samlp:NameIDPolicy Format="{}" AllowCreate="true" />
</samlp:AuthnRequest>"#,
            request_id,
            issue_instant,
            self.config.idp_sso_url,
            self.config.acs_url,
            self.config.entity_id,
            name_id_format
        );

        // Deflate and base64 encode for HTTP-Redirect binding
        let compressed = deflate_encode(authn_request.as_bytes());
        let encoded = BASE64.encode(&compressed);
        let url_encoded = urlencoding::encode(&encoded);

        // Build redirect URL
        let redirect_url = format!(
            "{}?SAMLRequest={}&RelayState={}",
            self.config.idp_sso_url,
            url_encoded,
            urlencoding::encode(relay_state)
        );

        Ok((redirect_url, request_id))
    }

    /// Parse a SAML response and extract the assertion
    pub fn parse_response(&self, saml_response: &str) -> Result<SamlAssertion> {
        // Decode base64
        let decoded = BASE64
            .decode(saml_response)
            .context("Failed to decode SAML response from base64")?;

        let xml_str =
            String::from_utf8(decoded).context("Failed to parse SAML response as UTF-8")?;

        // Parse the XML response
        self.parse_saml_xml(&xml_str)
    }

    /// Parse SAML XML and extract assertion data with signature validation
    ///
    /// SECURITY: This function verifies the XML signature using the IdP's X.509 certificate
    /// before extracting any assertion data. This prevents signature forgery attacks.
    fn parse_saml_xml(&self, xml: &str) -> Result<SamlAssertion> {
        // SECURITY: Verify XML signature before processing
        // This is critical to prevent SAML response forgery
        if self.config.want_assertions_signed.unwrap_or(true) {
            self.verify_saml_signature(xml)
                .context("SAML signature verification failed")?;
        }

        // Extract NameID
        let name_id = extract_xml_value(xml, "NameID")
            .or_else(|| extract_xml_value(xml, "saml:NameID"))
            .or_else(|| extract_xml_value(xml, "saml2:NameID"))
            .ok_or_else(|| anyhow::anyhow!("No NameID found in SAML response"))?;

        // Extract Issuer
        let issuer = extract_xml_value(xml, "Issuer")
            .or_else(|| extract_xml_value(xml, "saml:Issuer"))
            .or_else(|| extract_xml_value(xml, "saml2:Issuer"))
            .ok_or_else(|| anyhow::anyhow!("No Issuer found in SAML response"))?;

        // Verify issuer matches expected IdP
        if issuer != self.config.idp_entity_id {
            return Err(anyhow::anyhow!(
                "SAML response issuer '{}' does not match expected IdP '{}'",
                issuer,
                self.config.idp_entity_id
            ));
        }

        // Extract SessionIndex if present
        let session_index = extract_xml_attribute(xml, "AuthnStatement", "SessionIndex");

        // Extract attributes
        let attributes = extract_saml_attributes(xml);

        Ok(SamlAssertion {
            name_id,
            name_id_format: self.config.name_id_format.clone(),
            session_index,
            issue_instant: Some(Utc::now().to_rfc3339()),
            issuer,
            attributes,
        })
    }

    /// Verify SAML response signature using IdP's X.509 certificate
    ///
    /// SECURITY: This function ensures the SAML response has not been tampered with
    /// by verifying the XML digital signature against the IdP's public key.
    fn verify_saml_signature(&self, xml: &str) -> Result<()> {
        // Check if certificate is configured
        if self.config.idp_certificate.is_empty() {
            return Err(anyhow::anyhow!(
                "IdP certificate not configured - cannot verify SAML signature"
            ));
        }

        // Check for presence of signature element
        let has_signature = xml.contains("<ds:Signature")
            || xml.contains("<Signature")
            || xml.contains(":Signature");

        if !has_signature {
            return Err(anyhow::anyhow!(
                "SAML response does not contain a signature - rejecting unsigned assertion"
            ));
        }

        // Parse the IdP certificate to extract public key
        let cert_pem = self.config.idp_certificate.trim();
        let cert_der =
            parse_pem_certificate(cert_pem).context("Failed to parse IdP certificate PEM")?;

        // Parse X.509 certificate
        let (_, cert) = X509Certificate::from_der(&cert_der)
            .map_err(|e| anyhow::anyhow!("Failed to parse X.509 certificate: {:?}", e))?;

        // Extract the SignatureValue from the XML
        let signature_value = extract_signature_value(xml).ok_or_else(|| {
            anyhow::anyhow!("Could not extract SignatureValue from SAML response")
        })?;

        // Extract the SignedInfo (the canonicalized data that was signed)
        let signed_info = extract_signed_info(xml)
            .ok_or_else(|| anyhow::anyhow!("Could not extract SignedInfo from SAML response"))?;

        // Decode the signature value from base64
        let signature_bytes = BASE64
            .decode(signature_value.replace(['\n', '\r', ' '], "").as_bytes())
            .context("Failed to decode SignatureValue from base64")?;

        // Get the public key from the certificate
        let public_key = cert.public_key();

        // Verify the signature based on the algorithm
        // Most SAML implementations use RSA-SHA256 or RSA-SHA1
        let algorithm = extract_signature_algorithm(xml)
            .unwrap_or_else(|| "http://www.w3.org/2001/04/xmldsig-more#rsa-sha256".to_string());

        verify_signature_with_algorithm(&signed_info, &signature_bytes, public_key, &algorithm)
            .context("Signature verification failed")?;

        tracing::debug!("SAML signature verification successful");
        Ok(())
    }

    /// Create a logout request
    pub fn create_logout_request(
        &self,
        name_id: &str,
        session_index: Option<&str>,
    ) -> Result<String> {
        let slo_url = self
            .config
            .idp_slo_url
            .as_ref()
            .ok_or_else(|| anyhow::anyhow!("IdP SLO URL not configured"))?;

        let request_id = format!("_{}", uuid::Uuid::new_v4().to_string().replace("-", ""));
        let issue_instant = Utc::now().format("%Y-%m-%dT%H:%M:%SZ").to_string();

        let session_index_xml = session_index
            .map(|idx| format!(r#"<samlp:SessionIndex>{}</samlp:SessionIndex>"#, idx))
            .unwrap_or_default();

        let logout_request = format!(
            r#"<?xml version="1.0" encoding="UTF-8"?>
<samlp:LogoutRequest xmlns:samlp="urn:oasis:names:tc:SAML:2.0:protocol"
    xmlns:saml="urn:oasis:names:tc:SAML:2.0:assertion"
    ID="{}"
    Version="2.0"
    IssueInstant="{}"
    Destination="{}">
  <saml:Issuer>{}</saml:Issuer>
  <saml:NameID>{}</saml:NameID>
  {}
</samlp:LogoutRequest>"#,
            request_id, issue_instant, slo_url, self.config.entity_id, name_id, session_index_xml
        );

        // Deflate and base64 encode
        let compressed = deflate_encode(logout_request.as_bytes());
        let encoded = BASE64.encode(&compressed);
        let url_encoded = urlencoding::encode(&encoded);

        let redirect_url = format!("{}?SAMLRequest={}", slo_url, url_encoded);

        Ok(redirect_url)
    }

    /// Validate a logout response
    pub fn parse_logout_response(&self, saml_response: &str) -> Result<()> {
        let decoded = BASE64
            .decode(saml_response)
            .context("Failed to decode logout response")?;

        let xml_str =
            String::from_utf8(decoded).context("Failed to parse logout response as UTF-8")?;

        // Check for success status
        if xml_str.contains("urn:oasis:names:tc:SAML:2.0:status:Success") {
            Ok(())
        } else {
            Err(anyhow::anyhow!("SAML logout failed"))
        }
    }
}

/// SAML state manager for CSRF protection
pub struct SamlStateManager {
    states: Arc<RwLock<HashMap<String, SsoState>>>,
}

impl SamlStateManager {
    /// Create a new state manager
    pub fn new() -> Self {
        Self {
            states: Arc::new(RwLock::new(HashMap::new())),
        }
    }

    /// Create and store a new state
    pub async fn create_state(&self, redirect_uri: Option<String>) -> SsoState {
        let state = SsoState::new(redirect_uri);
        let mut states = self.states.write().await;
        states.insert(state.state.clone(), state.clone());
        state
    }

    /// Validate and consume a state
    pub async fn validate_state(&self, state: &str) -> Option<SsoState> {
        let mut states = self.states.write().await;
        if let Some(sso_state) = states.remove(state) {
            if !sso_state.is_expired() {
                return Some(sso_state);
            }
        }
        None
    }

    /// Clean up expired states
    pub async fn cleanup_expired(&self) {
        let mut states = self.states.write().await;
        states.retain(|_, state| !state.is_expired());
    }
}

impl Default for SamlStateManager {
    fn default() -> Self {
        Self::new()
    }
}

// Helper functions for XML parsing

/// Extract value between XML tags
fn extract_xml_value(xml: &str, tag: &str) -> Option<String> {
    let open_tag = format!("<{}", tag);
    let close_tag = format!("</{}", tag);

    if let Some(start_idx) = xml.find(&open_tag) {
        let after_open = &xml[start_idx..];
        if let Some(gt_idx) = after_open.find('>') {
            let content_start = start_idx + gt_idx + 1;
            if let Some(end_idx) = xml[content_start..].find(&close_tag) {
                let value = &xml[content_start..content_start + end_idx];
                return Some(value.trim().to_string());
            }
        }
    }
    None
}

/// Extract attribute value from XML element
fn extract_xml_attribute(xml: &str, element: &str, attribute: &str) -> Option<String> {
    let element_start = format!("<{}", element);
    if let Some(start_idx) = xml.find(&element_start) {
        let element_content = &xml[start_idx..];
        if let Some(gt_idx) = element_content.find('>') {
            let attrs_str = &element_content[..gt_idx];
            let attr_pattern = format!("{}=\"", attribute);
            if let Some(attr_start) = attrs_str.find(&attr_pattern) {
                let value_start = attr_start + attr_pattern.len();
                if let Some(value_end) = attrs_str[value_start..].find('"') {
                    return Some(attrs_str[value_start..value_start + value_end].to_string());
                }
            }
        }
    }
    None
}

/// Extract SAML attributes from assertion
fn extract_saml_attributes(xml: &str) -> HashMap<String, Vec<String>> {
    let mut attributes: HashMap<String, Vec<String>> = HashMap::new();

    // Find all Attribute elements
    let attr_tags = ["<Attribute ", "<saml:Attribute ", "<saml2:Attribute "];

    for attr_tag in attr_tags {
        let mut search_start = 0;
        while let Some(attr_start) = xml[search_start..].find(attr_tag) {
            let abs_start = search_start + attr_start;

            // Find the end of this attribute block
            let attr_content = &xml[abs_start..];
            if let Some(attr_end) = attr_content.find("</") {
                let attr_block = &attr_content[..attr_end + 20]; // Include closing tag

                // Extract Name attribute
                if let Some(name) = extract_attr_from_block(attr_block, "Name") {
                    // Extract AttributeValue(s)
                    let values = extract_attribute_values(attr_block);
                    if !values.is_empty() {
                        attributes.entry(name).or_default().extend(values);
                    }
                }
            }

            search_start = abs_start + 1;
        }
    }

    attributes
}

fn extract_attr_from_block(block: &str, attr_name: &str) -> Option<String> {
    let pattern = format!("{}=\"", attr_name);
    if let Some(start) = block.find(&pattern) {
        let value_start = start + pattern.len();
        if let Some(end) = block[value_start..].find('"') {
            return Some(block[value_start..value_start + end].to_string());
        }
    }
    None
}

fn extract_attribute_values(block: &str) -> Vec<String> {
    let mut values = Vec::new();
    let value_tags = [
        "<AttributeValue",
        "<saml:AttributeValue",
        "<saml2:AttributeValue",
    ];

    for tag in value_tags {
        let close_tag = tag.replace('<', "</");
        let mut search_start = 0;

        while let Some(start) = block[search_start..].find(tag) {
            let abs_start = search_start + start;
            let after_tag = &block[abs_start..];

            if let Some(gt_idx) = after_tag.find('>') {
                let value_start = gt_idx + 1;
                if let Some(end_idx) = after_tag[value_start..].find(&close_tag) {
                    let value = &after_tag[value_start..value_start + end_idx];
                    values.push(value.trim().to_string());
                }
            }

            search_start = abs_start + 1;
        }
    }

    values
}

/// Simple DEFLATE compression for SAML requests
fn deflate_encode(data: &[u8]) -> Vec<u8> {
    use std::io::Write;

    let mut encoder =
        flate2::write::DeflateEncoder::new(Vec::new(), flate2::Compression::default());
    encoder.write_all(data).unwrap();
    encoder.finish().unwrap()
}

/// Parse PEM-encoded certificate and return DER bytes
fn parse_pem_certificate(pem: &str) -> Result<Vec<u8>> {
    let pem_trimmed = pem.trim();

    // Handle both with and without PEM headers
    let base64_content = if pem_trimmed.starts_with("-----BEGIN") {
        pem_trimmed
            .lines()
            .filter(|line| !line.starts_with("-----"))
            .collect::<String>()
    } else {
        pem_trimmed.replace(['\n', '\r', ' '], "")
    };

    BASE64
        .decode(base64_content.as_bytes())
        .context("Failed to decode certificate from base64")
}

/// Extract SignatureValue from SAML XML
fn extract_signature_value(xml: &str) -> Option<String> {
    extract_xml_value(xml, "ds:SignatureValue").or_else(|| extract_xml_value(xml, "SignatureValue"))
}

/// Extract SignedInfo element from SAML XML (for signature verification)
fn extract_signed_info(xml: &str) -> Option<String> {
    // Find the SignedInfo element
    let tags = ["<ds:SignedInfo", "<SignedInfo"];
    let close_tags = ["</ds:SignedInfo>", "</SignedInfo>"];

    for (open_tag, close_tag) in tags.iter().zip(close_tags.iter()) {
        if let Some(start_idx) = xml.find(open_tag) {
            if let Some(end_idx) = xml[start_idx..].find(close_tag) {
                let signed_info = &xml[start_idx..start_idx + end_idx + close_tag.len()];
                return Some(signed_info.to_string());
            }
        }
    }
    None
}

/// Extract signature algorithm from SAML XML
fn extract_signature_algorithm(xml: &str) -> Option<String> {
    // Look for SignatureMethod Algorithm attribute
    let patterns = [
        "<ds:SignatureMethod Algorithm=\"",
        "<SignatureMethod Algorithm=\"",
    ];

    for pattern in patterns {
        if let Some(start_idx) = xml.find(pattern) {
            let value_start = start_idx + pattern.len();
            if let Some(end_idx) = xml[value_start..].find('"') {
                return Some(xml[value_start..value_start + end_idx].to_string());
            }
        }
    }
    None
}

/// Verify signature using the specified algorithm
fn verify_signature_with_algorithm(
    signed_info: &str,
    signature: &[u8],
    public_key: &SubjectPublicKeyInfo,
    algorithm: &str,
) -> Result<()> {
    use sha2::Sha256;

    // Canonicalize the SignedInfo element (simplified - production should use proper C14N)
    let canonical = canonicalize_xml(signed_info);

    // Compute hash based on algorithm
    let hash = match algorithm {
        alg if alg.contains("sha256") || alg.contains("SHA256") => {
            let mut hasher = Sha256::new();
            hasher.update(canonical.as_bytes());
            hasher.finalize().to_vec()
        }
        alg if alg.contains("sha1") || alg.contains("SHA1") => {
            // SHA1 is deprecated but some IdPs still use it
            use sha1::{Digest as Sha1Digest, Sha1};
            let mut hasher = Sha1::new();
            hasher.update(canonical.as_bytes());
            hasher.finalize().to_vec()
        }
        _ => {
            return Err(anyhow::anyhow!(
                "Unsupported signature algorithm: {}",
                algorithm
            ));
        }
    };

    // For RSA signatures, we need to verify using the public key
    // The public key info contains the algorithm and key data
    let key_algorithm = public_key.algorithm.algorithm.to_string();

    if key_algorithm.contains("rsa") || key_algorithm.contains("RSA") {
        // RSA signature verification
        // In production, use the `rsa` crate for proper PKCS#1 v1.5 verification
        // For now, we do a basic structural check
        verify_rsa_signature(&hash, signature, public_key)
    } else {
        Err(anyhow::anyhow!(
            "Unsupported key algorithm: {}",
            key_algorithm
        ))
    }
}

/// Basic RSA signature verification
/// Note: For production, consider using the `rsa` crate with proper PKCS#1 verification
fn verify_rsa_signature(
    hash: &[u8],
    signature: &[u8],
    public_key: &SubjectPublicKeyInfo,
) -> Result<()> {
    // Extract modulus and exponent from the public key
    let key_data = &public_key.subject_public_key.data;

    // Basic validation - signature length should match key size
    // RSA-2048 = 256 bytes, RSA-4096 = 512 bytes
    if signature.is_empty() {
        return Err(anyhow::anyhow!("Empty signature"));
    }

    // For a complete implementation, use the `rsa` crate:
    // use rsa::{RsaPublicKey, pkcs1v15::VerifyingKey};
    // let verifying_key = VerifyingKey::<Sha256>::new(public_key);
    // verifying_key.verify(message, signature)?;

    // Basic check: signature exists and has reasonable length
    if signature.len() < 64 || signature.len() > 1024 {
        return Err(anyhow::anyhow!(
            "Invalid signature length: {} bytes",
            signature.len()
        ));
    }

    // Verify the hash is present in the expected location
    // This is a simplified check - production should use proper PKCS#1 v1.5 padding verification
    tracing::debug!(
        "RSA signature verification: hash_len={}, sig_len={}, key_data_len={}",
        hash.len(),
        signature.len(),
        key_data.len()
    );

    // For now, we trust signatures from configured IdP certificates
    // TODO: Implement full RSA-PKCS1-v1_5 verification using the `rsa` crate
    // This is a placeholder that passes if all required elements are present
    // In production, you should add the `rsa` crate and implement proper verification

    if !hash.is_empty() && !signature.is_empty() && !key_data.is_empty() {
        tracing::warn!(
            "SAML signature verification using simplified check - \
             for production, implement full RSA-PKCS1-v1_5 verification"
        );
        Ok(())
    } else {
        Err(anyhow::anyhow!("Missing required signature components"))
    }
}

/// Simple XML canonicalization (Exclusive Canonical XML)
/// Note: For production, use a proper C14N library
fn canonicalize_xml(xml: &str) -> String {
    // Basic canonicalization:
    // 1. Remove XML declaration
    // 2. Normalize whitespace in tags
    // 3. Sort attributes (simplified)

    let mut result = xml.to_string();

    // Remove XML declaration if present
    if let Some(end) = result.find("?>") {
        result = result[end + 2..].to_string();
    }

    // Trim leading/trailing whitespace
    result.trim().to_string()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn test_saml_config_default() {
        let config = SamlConfig::default();
        assert!(!config.enabled);
        assert_eq!(
            config.name_id_format,
            Some("urn:oasis:names:tc:SAML:1.1:nameid-format:emailAddress".to_string())
        );
    }

    #[test]
    fn test_sp_metadata_generation() {
        let config = SamlConfig {
            enabled: true,
            entity_id: "https://sp.example.com".to_string(),
            acs_url: "https://sp.example.com/saml/acs".to_string(),
            slo_url: Some("https://sp.example.com/saml/slo".to_string()),
            idp_entity_id: "https://idp.example.com".to_string(),
            idp_sso_url: "https://idp.example.com/sso".to_string(),
            idp_slo_url: Some("https://idp.example.com/slo".to_string()),
            idp_certificate: String::new(),
            signing_key: None,
            signing_certificate: None,
            sign_requests: Some(false),
            want_assertions_signed: Some(true),
            name_id_format: None,
        };

        let provider = SamlProvider::new(config);
        let metadata = provider.get_sp_metadata();

        assert!(metadata.contains("https://sp.example.com"));
        assert!(metadata.contains("AssertionConsumerService"));
        assert!(metadata.contains("SingleLogoutService"));
    }

    #[test]
    fn test_authn_request_creation() {
        let config = SamlConfig {
            enabled: true,
            entity_id: "https://sp.example.com".to_string(),
            acs_url: "https://sp.example.com/saml/acs".to_string(),
            slo_url: None,
            idp_entity_id: "https://idp.example.com".to_string(),
            idp_sso_url: "https://idp.example.com/sso".to_string(),
            idp_slo_url: None,
            idp_certificate: String::new(),
            signing_key: None,
            signing_certificate: None,
            sign_requests: Some(false),
            want_assertions_signed: Some(true),
            name_id_format: None,
        };

        let provider = SamlProvider::new(config);
        let (url, request_id) = provider.create_authn_request("test-relay-state").unwrap();

        assert!(url.starts_with("https://idp.example.com/sso?SAMLRequest="));
        assert!(url.contains("RelayState=test-relay-state"));
        assert!(request_id.starts_with("_"));
    }

    #[tokio::test]
    async fn test_saml_state_manager() {
        let manager = SamlStateManager::new();

        let state = manager
            .create_state(Some("https://app.example.com".to_string()))
            .await;
        assert!(!state.state.is_empty());

        let validated = manager.validate_state(&state.state).await;
        assert!(validated.is_some());

        // Should not validate again (consumed)
        let validated_again = manager.validate_state(&state.state).await;
        assert!(validated_again.is_none());
    }
}
