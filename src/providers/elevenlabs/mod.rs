//! ElevenLabs provider for text-to-speech (TTS)
//!
//! Supports high-quality voice synthesis and voice cloning.
//! API Documentation: https://elevenlabs.io/docs/api-reference

use anyhow::{anyhow, Context, Result};
use async_trait::async_trait;
use reqwest::{Client, ClientBuilder};
use serde::{Deserialize, Serialize};
use serde_json::{json, Value};
use std::collections::HashMap;
use std::time::Duration;

use crate::providers::ProviderTrait;

/// ElevenLabs API base URL
const ELEVENLABS_API_BASE: &str = "https://api.elevenlabs.io/v1";

/// Default voices available in ElevenLabs
#[derive(Debug, Clone)]
pub struct Voice {
    pub voice_id: String,
    pub name: String,
    pub category: String,
}

impl Voice {
    /// Get default voices
    pub fn defaults() -> Vec<Self> {
        vec![
            Voice {
                voice_id: "21m00Tcm4TlvDq8ikWAM".to_string(),
                name: "Rachel".to_string(),
                category: "premade".to_string(),
            },
            Voice {
                voice_id: "AZnzlk1XvdvUeBnXmlld".to_string(),
                name: "Domi".to_string(),
                category: "premade".to_string(),
            },
            Voice {
                voice_id: "EXAVITQu4vr4xnSDxMaL".to_string(),
                name: "Bella".to_string(),
                category: "premade".to_string(),
            },
            Voice {
                voice_id: "ErXwobaYiN019PkySvjV".to_string(),
                name: "Antoni".to_string(),
                category: "premade".to_string(),
            },
            Voice {
                voice_id: "MF3mGyEYCl7XYWbV9V6O".to_string(),
                name: "Elli".to_string(),
                category: "premade".to_string(),
            },
            Voice {
                voice_id: "TxGEqnHWrfWFTfGW9XjX".to_string(),
                name: "Josh".to_string(),
                category: "premade".to_string(),
            },
            Voice {
                voice_id: "VR6AewLTigWG4xSOukaG".to_string(),
                name: "Arnold".to_string(),
                category: "premade".to_string(),
            },
            Voice {
                voice_id: "pNInz6obpgDQGcFmaJgB".to_string(),
                name: "Adam".to_string(),
                category: "premade".to_string(),
            },
            Voice {
                voice_id: "yoZ06aMxZJJ28mfd3POQ".to_string(),
                name: "Sam".to_string(),
                category: "premade".to_string(),
            },
        ]
    }

    /// Get voice ID by name
    pub fn get_voice_id(name: &str) -> Option<String> {
        let name_lower = name.to_lowercase();
        Self::defaults()
            .iter()
            .find(|v| v.name.to_lowercase() == name_lower)
            .map(|v| v.voice_id.clone())
    }
}

/// ElevenLabs TTS model
#[derive(Debug, Clone, PartialEq)]
pub enum ElevenLabsModel {
    /// Eleven Multilingual v2 - Best quality
    MultilingualV2,
    /// Eleven Multilingual v1
    MultilingualV1,
    /// Eleven English v1 - English only
    EnglishV1,
    /// Eleven Turbo v2 - Fastest
    TurboV2,
    /// Eleven Turbo v2.5 - Latest turbo
    TurboV25,
}

impl ElevenLabsModel {
    /// Get the model ID for API requests
    pub fn model_id(&self) -> &'static str {
        match self {
            Self::MultilingualV2 => "eleven_multilingual_v2",
            Self::MultilingualV1 => "eleven_multilingual_v1",
            Self::EnglishV1 => "eleven_monolingual_v1",
            Self::TurboV2 => "eleven_turbo_v2",
            Self::TurboV25 => "eleven_turbo_v2_5",
        }
    }

    /// Parse model string
    #[allow(clippy::should_implement_trait)] // returns Option, not FromStr's Result
    pub fn from_str(model: &str) -> Option<Self> {
        let model_lower = model.to_lowercase();
        let model_clean = model_lower
            .trim_start_matches("elevenlabs/")
            .trim_start_matches("eleven_");

        match model_clean {
            "multilingual_v2" | "multilingual-v2" | "tts-1-hd" => Some(Self::MultilingualV2),
            "multilingual_v1" | "multilingual-v1" => Some(Self::MultilingualV1),
            "monolingual_v1" | "english_v1" | "english-v1" => Some(Self::EnglishV1),
            "turbo_v2" | "turbo-v2" | "tts-1" => Some(Self::TurboV2),
            "turbo_v2_5" | "turbo-v2.5" | "turbo-v25" => Some(Self::TurboV25),
            _ => None,
        }
    }
}

/// ElevenLabs TTS request
#[derive(Serialize)]
struct ElevenLabsTTSRequest {
    text: String,
    model_id: String,
    #[serde(skip_serializing_if = "Option::is_none")]
    voice_settings: Option<VoiceSettings>,
}

/// Voice settings for TTS
#[derive(Serialize)]
struct VoiceSettings {
    stability: f64,
    similarity_boost: f64,
    #[serde(skip_serializing_if = "Option::is_none")]
    style: Option<f64>,
    #[serde(skip_serializing_if = "Option::is_none")]
    use_speaker_boost: Option<bool>,
}

/// ElevenLabs voices list response
#[derive(Deserialize)]
struct VoicesResponse {
    voices: Vec<VoiceInfo>,
}

#[derive(Deserialize)]
pub struct VoiceInfo {
    voice_id: String,
    name: String,
    #[serde(default)]
    category: Option<String>,
    #[serde(default)]
    labels: Option<HashMap<String, String>>,
}

/// ElevenLabs provider client
pub struct ElevenLabsProvider {
    client: Client,
    api_key: String,
    model: ElevenLabsModel,
    model_string: String,
    default_voice_id: String,
}

impl ElevenLabsProvider {
    /// Create a new ElevenLabs provider
    pub fn new(api_key: String, model: ElevenLabsModel) -> Self {
        let client = ClientBuilder::new()
            .pool_max_idle_per_host(10)
            .timeout(Duration::from_secs(60))
            .build()
            .expect("Failed to create HTTP client");

        let model_string = model.model_id().to_string();

        Self {
            client,
            api_key,
            model,
            model_string,
            default_voice_id: "21m00Tcm4TlvDq8ikWAM".to_string(), // Rachel
        }
    }

    /// Create from model string
    pub fn from_model_string(model_str: &str, api_key: String) -> Result<Self> {
        let model = ElevenLabsModel::from_str(model_str).ok_or_else(|| {
            anyhow!(
                "Unknown ElevenLabs model: {}. Supported: multilingual_v2, multilingual_v1, \
                 english_v1, turbo_v2, turbo_v2_5, tts-1, tts-1-hd",
                model_str
            )
        })?;

        Ok(Self::new(api_key, model))
    }

    /// Generate speech from text
    pub async fn text_to_speech(
        &self,
        text: &str,
        params: &HashMap<String, Value>,
    ) -> Result<Vec<u8>> {
        // Get voice ID from params or use default
        let voice_id = params
            .get("voice")
            .and_then(|v| v.as_str())
            .and_then(|v| {
                // Check if it's a voice name or voice ID
                if v.len() == 21 && v.chars().all(|c| c.is_alphanumeric()) {
                    Some(v.to_string())
                } else {
                    Voice::get_voice_id(v)
                }
            })
            .unwrap_or_else(|| self.default_voice_id.clone());

        let endpoint = format!("{}/text-to-speech/{}", ELEVENLABS_API_BASE, voice_id);

        // Get voice settings from params
        let stability = params
            .get("stability")
            .and_then(|v| v.as_f64())
            .unwrap_or(0.5);
        let similarity_boost = params
            .get("similarity_boost")
            .and_then(|v| v.as_f64())
            .unwrap_or(0.75);
        let style = params.get("style").and_then(|v| v.as_f64());
        let use_speaker_boost = params.get("use_speaker_boost").and_then(|v| v.as_bool());

        let request = ElevenLabsTTSRequest {
            text: text.to_string(),
            model_id: self.model.model_id().to_string(),
            voice_settings: Some(VoiceSettings {
                stability,
                similarity_boost,
                style,
                use_speaker_boost,
            }),
        };

        // Get output format
        let output_format = params
            .get("response_format")
            .and_then(|v| v.as_str())
            .unwrap_or("mp3");

        let response = self
            .client
            .post(&endpoint)
            .header("xi-api-key", &self.api_key)
            .header("Content-Type", "application/json")
            .header("Accept", format!("audio/{}", output_format))
            .query(&[("output_format", output_format)])
            .json(&request)
            .send()
            .await
            .context("Failed to send request to ElevenLabs")?;

        let status = response.status();
        if !status.is_success() {
            let error_text = response.text().await.unwrap_or_default();
            return Err(anyhow!("ElevenLabs API error ({}): {}", status, error_text));
        }

        let audio_bytes = response
            .bytes()
            .await
            .context("Failed to read audio response")?;

        Ok(audio_bytes.to_vec())
    }

    /// List available voices
    pub async fn list_voices(&self) -> Result<Vec<VoiceInfo>> {
        let endpoint = format!("{}/voices", ELEVENLABS_API_BASE);

        let response = self
            .client
            .get(&endpoint)
            .header("xi-api-key", &self.api_key)
            .send()
            .await
            .context("Failed to fetch voices from ElevenLabs")?;

        let status = response.status();
        if !status.is_success() {
            let error_text = response.text().await.unwrap_or_default();
            return Err(anyhow!("ElevenLabs API error ({}): {}", status, error_text));
        }

        let voices_response: VoicesResponse = response
            .json()
            .await
            .context("Failed to parse voices response")?;

        Ok(voices_response.voices)
    }

    /// List supported models
    pub fn supported_models() -> Vec<&'static str> {
        vec![
            "elevenlabs/multilingual_v2",
            "elevenlabs/multilingual_v1",
            "elevenlabs/english_v1",
            "elevenlabs/turbo_v2",
            "elevenlabs/turbo_v2_5",
            "elevenlabs/tts-1",    // OpenAI-compatible alias
            "elevenlabs/tts-1-hd", // OpenAI-compatible alias
        ]
    }
}

#[async_trait]
impl ProviderTrait for ElevenLabsProvider {
    async fn chat_completion(
        &self,
        _messages: Value,
        _params: HashMap<String, Value>,
    ) -> Result<Value> {
        Err(anyhow!(
            "ElevenLabs does not support chat completions. Use audio/speech endpoint instead."
        ))
    }

    async fn embedding(&self, _input: Value, _params: HashMap<String, Value>) -> Result<Value> {
        Err(anyhow!("ElevenLabs does not support embeddings."))
    }

    async fn list_models(&self) -> Result<Value> {
        Ok(json!({
            "object": "list",
            "data": Self::supported_models().iter().map(|m| {
                json!({
                    "id": m,
                    "object": "model",
                    "created": 1700000000,
                    "owned_by": "elevenlabs",
                    "capabilities": {
                        "text_to_speech": true,
                        "chat": false,
                        "embeddings": false,
                    }
                })
            }).collect::<Vec<_>>()
        }))
    }

    fn get_model_info(&self) -> Value {
        json!({
            "id": format!("elevenlabs/{}", self.model_string),
            "provider": "elevenlabs",
            "capabilities": {
                "text_to_speech": true,
                "chat": false,
                "embeddings": false,
            }
        })
    }

    fn get_provider_name(&self) -> &str {
        "elevenlabs"
    }

    fn supports_streaming(&self) -> bool {
        true // ElevenLabs supports streaming audio
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn test_model_parsing() {
        assert_eq!(
            ElevenLabsModel::from_str("multilingual_v2"),
            Some(ElevenLabsModel::MultilingualV2)
        );
        assert_eq!(
            ElevenLabsModel::from_str("elevenlabs/turbo_v2"),
            Some(ElevenLabsModel::TurboV2)
        );
        assert_eq!(
            ElevenLabsModel::from_str("tts-1"),
            Some(ElevenLabsModel::TurboV2)
        );
        assert_eq!(
            ElevenLabsModel::from_str("tts-1-hd"),
            Some(ElevenLabsModel::MultilingualV2)
        );
    }

    #[test]
    fn test_voice_lookup() {
        assert!(Voice::get_voice_id("Rachel").is_some());
        assert!(Voice::get_voice_id("Adam").is_some());
        assert!(Voice::get_voice_id("NonExistent").is_none());
    }

    #[test]
    fn test_supported_models() {
        let models = ElevenLabsProvider::supported_models();
        assert!(models.contains(&"elevenlabs/multilingual_v2"));
        assert!(models.contains(&"elevenlabs/tts-1"));
        assert!(models.len() >= 5);
    }
}
