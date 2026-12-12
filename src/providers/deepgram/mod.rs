//! Deepgram provider for speech-to-text (STT) and transcription
//!
//! Supports real-time and batch transcription with multiple models.
//! API Documentation: https://developers.deepgram.com/docs

use anyhow::{anyhow, Context, Result};
use async_trait::async_trait;
use reqwest::{Client, ClientBuilder};
use serde::Deserialize;
use serde_json::{json, Value};
use std::collections::HashMap;
use std::time::Duration;

use crate::providers::ProviderTrait;

/// Deepgram API base URL
const DEEPGRAM_API_BASE: &str = "https://api.deepgram.com/v1";

/// Deepgram transcription model
#[derive(Debug, Clone, PartialEq)]
pub enum DeepgramModel {
    /// Nova-2 - Best accuracy and speed
    Nova2,
    /// Nova-2 General
    Nova2General,
    /// Nova-2 Meeting
    Nova2Meeting,
    /// Nova-2 Phonecall
    Nova2Phonecall,
    /// Nova-2 Finance
    Nova2Finance,
    /// Nova-2 Conversational AI
    Nova2ConversationalAI,
    /// Nova-2 Voicemail
    Nova2Voicemail,
    /// Nova-2 Video
    Nova2Video,
    /// Nova-2 Medical
    Nova2Medical,
    /// Nova-2 Drivethru
    Nova2Drivethru,
    /// Nova-2 Automotive
    Nova2Automotive,
    /// Enhanced - Legacy enhanced model
    Enhanced,
    /// Base - Legacy base model
    Base,
    /// Whisper (OpenAI Whisper via Deepgram)
    Whisper,
    /// Whisper Large
    WhisperLarge,
    /// Whisper Medium
    WhisperMedium,
    /// Whisper Small
    WhisperSmall,
    /// Whisper Tiny
    WhisperTiny,
}

impl DeepgramModel {
    /// Get the model ID for API requests
    pub fn model_id(&self) -> &'static str {
        match self {
            Self::Nova2 => "nova-2",
            Self::Nova2General => "nova-2-general",
            Self::Nova2Meeting => "nova-2-meeting",
            Self::Nova2Phonecall => "nova-2-phonecall",
            Self::Nova2Finance => "nova-2-finance",
            Self::Nova2ConversationalAI => "nova-2-conversationalai",
            Self::Nova2Voicemail => "nova-2-voicemail",
            Self::Nova2Video => "nova-2-video",
            Self::Nova2Medical => "nova-2-medical",
            Self::Nova2Drivethru => "nova-2-drivethru",
            Self::Nova2Automotive => "nova-2-automotive",
            Self::Enhanced => "enhanced",
            Self::Base => "base",
            Self::Whisper => "whisper",
            Self::WhisperLarge => "whisper-large",
            Self::WhisperMedium => "whisper-medium",
            Self::WhisperSmall => "whisper-small",
            Self::WhisperTiny => "whisper-tiny",
        }
    }

    /// Parse model string
    #[allow(clippy::should_implement_trait)] // returns Option, not FromStr's Result
    pub fn from_str(model: &str) -> Option<Self> {
        let model_lower = model.to_lowercase();
        let model_clean = model_lower.trim_start_matches("deepgram/");

        match model_clean {
            "nova-2" | "nova2" => Some(Self::Nova2),
            "nova-2-general" | "nova2-general" => Some(Self::Nova2General),
            "nova-2-meeting" | "nova2-meeting" => Some(Self::Nova2Meeting),
            "nova-2-phonecall" | "nova2-phonecall" => Some(Self::Nova2Phonecall),
            "nova-2-finance" | "nova2-finance" => Some(Self::Nova2Finance),
            "nova-2-conversationalai" | "nova2-conversationalai" => {
                Some(Self::Nova2ConversationalAI)
            }
            "nova-2-voicemail" | "nova2-voicemail" => Some(Self::Nova2Voicemail),
            "nova-2-video" | "nova2-video" => Some(Self::Nova2Video),
            "nova-2-medical" | "nova2-medical" => Some(Self::Nova2Medical),
            "nova-2-drivethru" | "nova2-drivethru" => Some(Self::Nova2Drivethru),
            "nova-2-automotive" | "nova2-automotive" => Some(Self::Nova2Automotive),
            "enhanced" => Some(Self::Enhanced),
            "base" => Some(Self::Base),
            "whisper" | "whisper-1" => Some(Self::Whisper), // OpenAI-compatible alias
            "whisper-large" => Some(Self::WhisperLarge),
            "whisper-medium" => Some(Self::WhisperMedium),
            "whisper-small" => Some(Self::WhisperSmall),
            "whisper-tiny" => Some(Self::WhisperTiny),
            _ => None,
        }
    }
}

/// Deepgram transcription response
#[derive(Deserialize)]
struct DeepgramResponse {
    results: DeepgramResults,
    metadata: DeepgramMetadata,
}

#[derive(Deserialize)]
struct DeepgramResults {
    channels: Vec<DeepgramChannel>,
}

#[derive(Deserialize)]
struct DeepgramChannel {
    alternatives: Vec<DeepgramAlternative>,
}

#[derive(Deserialize)]
struct DeepgramAlternative {
    transcript: String,
    confidence: f64,
    #[serde(default)]
    words: Vec<DeepgramWord>,
}

#[derive(Deserialize)]
struct DeepgramWord {
    word: String,
    start: f64,
    end: f64,
    confidence: f64,
    #[serde(default)]
    punctuated_word: Option<String>,
}

#[derive(Deserialize)]
struct DeepgramMetadata {
    #[serde(default)]
    request_id: Option<String>,
    #[serde(default)]
    duration: Option<f64>,
    #[serde(default)]
    channels: Option<u32>,
}

/// Deepgram provider client
pub struct DeepgramProvider {
    client: Client,
    api_key: String,
    model: DeepgramModel,
    model_string: String,
}

impl DeepgramProvider {
    /// Create a new Deepgram provider
    pub fn new(api_key: String, model: DeepgramModel) -> Self {
        let client = ClientBuilder::new()
            .pool_max_idle_per_host(10)
            .timeout(Duration::from_secs(300)) // Longer timeout for transcription
            .build()
            .expect("Failed to create HTTP client");

        let model_string = model.model_id().to_string();

        Self {
            client,
            api_key,
            model,
            model_string,
        }
    }

    /// Create from model string
    pub fn from_model_string(model_str: &str, api_key: String) -> Result<Self> {
        let model = DeepgramModel::from_str(model_str).ok_or_else(|| {
            anyhow!(
                "Unknown Deepgram model: {}. Supported: nova-2, nova-2-general, nova-2-meeting, \
                 nova-2-phonecall, enhanced, base, whisper, whisper-large, whisper-medium, \
                 whisper-small, whisper-tiny",
                model_str
            )
        })?;

        Ok(Self::new(api_key, model))
    }

    /// Transcribe audio from bytes
    pub async fn transcribe(
        &self,
        audio_data: &[u8],
        params: &HashMap<String, Value>,
    ) -> Result<Value> {
        let endpoint = format!("{}/listen", DEEPGRAM_API_BASE);

        // Build query parameters
        let mut query_params = vec![("model", self.model.model_id().to_string())];

        // Language
        if let Some(lang) = params.get("language").and_then(|v| v.as_str()) {
            query_params.push(("language", lang.to_string()));
        }

        // Enable punctuation
        if params
            .get("punctuate")
            .and_then(|v| v.as_bool())
            .unwrap_or(true)
        {
            query_params.push(("punctuate", "true".to_string()));
        }

        // Enable diarization (speaker detection)
        if let Some(diarize) = params.get("diarize").and_then(|v| v.as_bool()) {
            query_params.push(("diarize", diarize.to_string()));
        }

        // Enable smart format
        if let Some(smart_format) = params.get("smart_format").and_then(|v| v.as_bool()) {
            query_params.push(("smart_format", smart_format.to_string()));
        }

        // Enable utterances (sentence splitting)
        if let Some(utterances) = params.get("utterances").and_then(|v| v.as_bool()) {
            query_params.push(("utterances", utterances.to_string()));
        }

        // Detect language
        if let Some(detect_language) = params.get("detect_language").and_then(|v| v.as_bool()) {
            query_params.push(("detect_language", detect_language.to_string()));
        }

        // Timestamps format (word or segment)
        let timestamp_granularities = params
            .get("timestamp_granularities")
            .and_then(|v| v.as_array())
            .map(|arr| arr.iter().filter_map(|v| v.as_str()).collect::<Vec<_>>());

        // Detect content type from data or params
        let content_type = params
            .get("content_type")
            .and_then(|v| v.as_str())
            .unwrap_or("audio/mpeg");

        let response = self
            .client
            .post(&endpoint)
            .header("Authorization", format!("Token {}", self.api_key))
            .header("Content-Type", content_type)
            .query(&query_params)
            .body(audio_data.to_vec())
            .send()
            .await
            .context("Failed to send request to Deepgram")?;

        let status = response.status();
        if !status.is_success() {
            let error_text = response.text().await.unwrap_or_default();
            return Err(anyhow!("Deepgram API error ({}): {}", status, error_text));
        }

        let dg_response: DeepgramResponse = response
            .json()
            .await
            .context("Failed to parse Deepgram response")?;

        // Convert to OpenAI-compatible format
        let transcript = dg_response
            .results
            .channels
            .first()
            .and_then(|c| c.alternatives.first())
            .map(|a| a.transcript.clone())
            .unwrap_or_default();

        // Build segments if word-level timestamps are available
        let segments: Vec<Value> = if timestamp_granularities
            .as_ref()
            .map(|g| g.contains(&"word"))
            .unwrap_or(false)
        {
            dg_response
                .results
                .channels
                .first()
                .and_then(|c| c.alternatives.first())
                .map(|a| {
                    a.words
                        .iter()
                        .map(|w| {
                            json!({
                                "id": 0,
                                "seek": 0,
                                "start": w.start,
                                "end": w.end,
                                "text": w.punctuated_word.as_ref().unwrap_or(&w.word),
                                "tokens": [],
                                "temperature": 0.0,
                                "avg_logprob": 0.0,
                                "compression_ratio": 0.0,
                                "no_speech_prob": 0.0,
                            })
                        })
                        .collect()
                })
                .unwrap_or_default()
        } else {
            vec![]
        };

        // Build words if requested
        let words: Vec<Value> = if timestamp_granularities
            .as_ref()
            .map(|g| g.contains(&"word"))
            .unwrap_or(false)
        {
            dg_response
                .results
                .channels
                .first()
                .and_then(|c| c.alternatives.first())
                .map(|a| {
                    a.words
                        .iter()
                        .map(|w| {
                            json!({
                                "word": w.punctuated_word.as_ref().unwrap_or(&w.word),
                                "start": w.start,
                                "end": w.end,
                            })
                        })
                        .collect()
                })
                .unwrap_or_default()
        } else {
            vec![]
        };

        let mut result = json!({
            "text": transcript,
            "task": "transcribe",
            "language": params.get("language").and_then(|v| v.as_str()).unwrap_or("en"),
            "duration": dg_response.metadata.duration.unwrap_or(0.0),
            "model": self.model_string,
            "provider": "deepgram",
        });

        if !segments.is_empty() {
            result["segments"] = json!(segments);
        }

        if !words.is_empty() {
            result["words"] = json!(words);
        }

        Ok(result)
    }

    /// Transcribe audio from URL
    pub async fn transcribe_url(
        &self,
        url: &str,
        params: &HashMap<String, Value>,
    ) -> Result<Value> {
        let endpoint = format!("{}/listen", DEEPGRAM_API_BASE);

        // Build query parameters
        let mut query_params = vec![("model", self.model.model_id().to_string())];

        if let Some(lang) = params.get("language").and_then(|v| v.as_str()) {
            query_params.push(("language", lang.to_string()));
        }

        query_params.push(("punctuate", "true".to_string()));

        let request_body = json!({
            "url": url
        });

        let response = self
            .client
            .post(&endpoint)
            .header("Authorization", format!("Token {}", self.api_key))
            .header("Content-Type", "application/json")
            .query(&query_params)
            .json(&request_body)
            .send()
            .await
            .context("Failed to send request to Deepgram")?;

        let status = response.status();
        if !status.is_success() {
            let error_text = response.text().await.unwrap_or_default();
            return Err(anyhow!("Deepgram API error ({}): {}", status, error_text));
        }

        let dg_response: DeepgramResponse = response
            .json()
            .await
            .context("Failed to parse Deepgram response")?;

        let transcript = dg_response
            .results
            .channels
            .first()
            .and_then(|c| c.alternatives.first())
            .map(|a| a.transcript.clone())
            .unwrap_or_default();

        Ok(json!({
            "text": transcript,
            "task": "transcribe",
            "language": params.get("language").and_then(|v| v.as_str()).unwrap_or("en"),
            "duration": dg_response.metadata.duration.unwrap_or(0.0),
            "model": self.model_string,
            "provider": "deepgram",
        }))
    }

    /// List supported models
    pub fn supported_models() -> Vec<&'static str> {
        vec![
            "deepgram/nova-2",
            "deepgram/nova-2-general",
            "deepgram/nova-2-meeting",
            "deepgram/nova-2-phonecall",
            "deepgram/nova-2-finance",
            "deepgram/nova-2-conversationalai",
            "deepgram/nova-2-voicemail",
            "deepgram/nova-2-video",
            "deepgram/nova-2-medical",
            "deepgram/enhanced",
            "deepgram/base",
            "deepgram/whisper",
            "deepgram/whisper-large",
            "deepgram/whisper-medium",
            "deepgram/whisper-small",
            "deepgram/whisper-tiny",
        ]
    }
}

#[async_trait]
impl ProviderTrait for DeepgramProvider {
    async fn chat_completion(
        &self,
        _messages: Value,
        _params: HashMap<String, Value>,
    ) -> Result<Value> {
        Err(anyhow!(
            "Deepgram does not support chat completions. Use audio/transcriptions endpoint instead."
        ))
    }

    async fn embedding(&self, _input: Value, _params: HashMap<String, Value>) -> Result<Value> {
        Err(anyhow!("Deepgram does not support embeddings."))
    }

    async fn list_models(&self) -> Result<Value> {
        Ok(json!({
            "object": "list",
            "data": Self::supported_models().iter().map(|m| {
                json!({
                    "id": m,
                    "object": "model",
                    "created": 1700000000,
                    "owned_by": "deepgram",
                    "capabilities": {
                        "speech_to_text": true,
                        "chat": false,
                        "embeddings": false,
                    }
                })
            }).collect::<Vec<_>>()
        }))
    }

    fn get_model_info(&self) -> Value {
        json!({
            "id": format!("deepgram/{}", self.model_string),
            "provider": "deepgram",
            "capabilities": {
                "speech_to_text": true,
                "chat": false,
                "embeddings": false,
            }
        })
    }

    fn get_provider_name(&self) -> &str {
        "deepgram"
    }

    fn supports_streaming(&self) -> bool {
        true // Deepgram supports real-time streaming
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn test_model_parsing() {
        assert_eq!(
            DeepgramModel::from_str("nova-2"),
            Some(DeepgramModel::Nova2)
        );
        assert_eq!(
            DeepgramModel::from_str("deepgram/nova-2-meeting"),
            Some(DeepgramModel::Nova2Meeting)
        );
        assert_eq!(
            DeepgramModel::from_str("whisper-1"),
            Some(DeepgramModel::Whisper)
        ); // OpenAI-compatible
        assert_eq!(
            DeepgramModel::from_str("whisper-large"),
            Some(DeepgramModel::WhisperLarge)
        );
    }

    #[test]
    fn test_supported_models() {
        let models = DeepgramProvider::supported_models();
        assert!(models.contains(&"deepgram/nova-2"));
        assert!(models.contains(&"deepgram/whisper"));
        assert!(models.len() >= 15);
    }
}
