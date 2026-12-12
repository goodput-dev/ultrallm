//! The `CompatibleProviderType` enum and its associated methods.

/// Supported OpenAI-compatible provider types
#[derive(Debug, Clone, PartialEq)]
pub enum CompatibleProviderType {
    /// Generic OpenAI-compatible endpoint
    Generic,
    /// LM Studio local inference
    LMStudio,
    /// HuggingFace Text Generation Inference
    TGI,
    /// Xinference
    Xinference,
    /// LocalAI
    LocalAI,
    /// Cerebras inference
    Cerebras,
    /// OctoAI
    OctoAI,
    /// Sambanova
    Sambanova,
    /// Alibaba Qwen (DashScope)
    Qwen,
    /// Moonshot AI (Kimi)
    Moonshot,
    /// Baichuan AI
    Baichuan,
    /// MiniMax AI
    MiniMax,
    /// 01.AI Yi models
    Yi,
    /// Lepton AI
    Lepton,
    /// Baseten inference
    Baseten,
    /// Upstage (Solar models)
    Upstage,
    /// Reka AI (multimodal)
    Reka,
    /// Jina AI (embeddings/reranking only)
    Jina,
    /// Hyperbolic (decentralized inference)
    Hyperbolic,
    /// Novita AI (multi-model platform)
    Novita,
    /// FriendliAI (optimized inference)
    FriendliAI,
    /// Lambda AI (Lambda Labs)
    Lambda,
    /// NLP Cloud
    NLPCloud,
    /// Nebius AI Studio (European cloud)
    Nebius,
    /// Scaleway Generative APIs (French cloud)
    Scaleway,
    /// OVHCloud AI Endpoints (European cloud)
    OVHCloud,
    /// AI71 (UAE-based LLM provider)
    AI71,
    /// Volcano Engine (ByteDance cloud)
    Volcano,
    /// RunPod Serverless (GPU cloud)
    RunPod,
    /// Modal (serverless ML platform)
    Modal,
    /// Groq Cloud (already have dedicated, but alias here)
    /// Anyscale Endpoints (already have dedicated)
    /// SiliconFlow (Chinese inference platform)
    SiliconFlow,
    /// Featherless AI (open-source model hosting)
    FeatherlessAI,
    /// Glhf.chat (open-source model hosting)
    Glhf,
    /// Inference.net (serverless GPU inference)
    InferenceNet,
    /// Cloudflare AI Gateway (unified API gateway)
    CloudflareGateway,
    /// LlamaCpp Server (local inference with llama.cpp)
    LlamaCpp,
    /// Predibase (LoRA fine-tuning platform)
    Predibase,
    /// Helicone (observability + routing gateway)
    Helicone,
    /// AnyScale Endpoints v2 (Ray-based inference)
    AnyscaleV2,
    /// Groq Whisper (audio transcription)
    GroqWhisper,
    /// Together AI Turbo (enhanced models)
    TogetherTurbo,
    /// Fireworks Function (function calling focus)
    FireworksFunction,
    /// OpenAI Realtime API (WebSocket realtime)
    OpenAIRealtime,
    /// Cohere Command R+ (enterprise retrieval)
    CohereCommandRPlus,
    /// Azure AI Studio (unified Azure AI)
    AzureAIStudio,
    // Phase 2: Regional Providers
    /// Sarvam.ai (Indian languages)
    Sarvam,
    /// G42 AI (UAE sovereign cloud)
    G42,
    /// Cohere EU (EU data residency)
    CohereEU,
    /// Azure EU (EU Azure endpoints)
    AzureEU,
    /// Yandex GPT (Russian language)
    YandexGPT,
    /// Tencent Hunyuan (Chinese cloud)
    TencentHunyuan,
    /// NAVER HyperCLOVA (Korean language)
    NAVERHyperCLOVA,
    /// Kakao Brain (Korean AI)
    KakaoBrain,
    /// SeaLLMs (Southeast Asian languages)
    SeaLLMs,
    /// Baidu ERNIE (enhanced, Chinese)
    BaiduERNIE,
    /// SenseTime (Chinese vision + LLM)
    SenseTime,
    /// BytePlus (ByteDance international)
    BytePlus,
    // Phase 3: Multi-Modal Expansion
    /// Black Forest Labs (FLUX image generation)
    BlackForestLabs,
    /// Recraft (design-focused image generation)
    Recraft,
    /// PlayHT (text-to-speech with voice cloning)
    PlayHT,
    /// AssemblyAI (enterprise speech-to-text)
    AssemblyAI,
    /// Cartesia (low-latency TTS)
    Cartesia,
    /// Azure Speech (Microsoft Speech Services)
    AzureSpeech,
    /// Google Cloud Speech (Google STT)
    GoogleSpeech,
    /// Hume AI (emotionally intelligent AI)
    HumeAI,
}

impl CompatibleProviderType {
    /// Get the default base URL for this provider type
    pub fn default_base_url(&self) -> Option<&'static str> {
        match self {
            Self::Generic => None,
            Self::LMStudio => Some("http://localhost:1234/v1"),
            Self::TGI => Some("http://localhost:8080/v1"),
            Self::Xinference => Some("http://localhost:9997/v1"),
            Self::LocalAI => Some("http://localhost:8080/v1"),
            Self::Cerebras => Some("https://api.cerebras.ai/v1"),
            Self::OctoAI => Some("https://text.octoai.run/v1"),
            Self::Sambanova => Some("https://api.sambanova.ai/v1"),
            Self::Qwen => Some("https://dashscope-intl.aliyuncs.com/compatible-mode/v1"),
            Self::Moonshot => Some("https://api.moonshot.cn/v1"),
            Self::Baichuan => Some("https://api.baichuan-ai.com/v1"),
            Self::MiniMax => Some("https://api.minimax.io/v1"),
            Self::Yi => Some("https://api.01.ai/v1"),
            Self::Lepton => None, // Dynamic URL based on model: https://{model}.lepton.run/api/v1
            Self::Baseten => Some("https://inference.baseten.co/v1"),
            Self::Upstage => Some("https://api.upstage.ai/v1"),
            Self::Reka => Some("https://api.reka.ai/v1"),
            Self::Jina => Some("https://api.jina.ai/v1"),
            Self::Hyperbolic => Some("https://api.hyperbolic.xyz/v1"),
            Self::Novita => Some("https://api.novita.ai/v3/openai"),
            Self::FriendliAI => Some("https://inference.friendli.ai/v1"),
            Self::Lambda => Some("https://api.lambdalabs.com/v1"),
            Self::NLPCloud => Some("https://api.nlpcloud.io/v1"),
            Self::Nebius => Some("https://api.studio.nebius.ai/v1"),
            Self::Scaleway => Some("https://api.scaleway.ai/v1"),
            Self::OVHCloud => Some("https://api.ai.cloud.ovh.net/v1"),
            Self::AI71 => Some("https://api.ai71.ai/v1"),
            Self::Volcano => Some("https://ark.cn-beijing.volces.com/api/v3"),
            Self::RunPod => None, // Dynamic URL: https://api.runpod.ai/v2/{endpoint_id}/openai/v1
            Self::Modal => None,  // Dynamic URL based on deployment
            Self::SiliconFlow => Some("https://api.siliconflow.cn/v1"),
            Self::FeatherlessAI => Some("https://api.featherless.ai/v1"),
            Self::Glhf => Some("https://glhf.chat/api/openai/v1"),
            Self::InferenceNet => Some("https://api.inference.net/v1"),
            Self::CloudflareGateway => None, // Dynamic: https://gateway.ai.cloudflare.com/v1/{account_id}/{gateway_slug}
            Self::LlamaCpp => Some("http://localhost:8080/v1"),
            Self::Predibase => Some("https://serving.app.predibase.com/v1"),
            Self::Helicone => None, // Dynamic: proxies to other providers
            Self::AnyscaleV2 => Some("https://api.endpoints.anyscale.com/v1"),
            Self::GroqWhisper => Some("https://api.groq.com/openai/v1"),
            Self::TogetherTurbo => Some("https://api.together.xyz/v1"),
            Self::FireworksFunction => Some("https://api.fireworks.ai/inference/v1"),
            Self::OpenAIRealtime => Some("https://api.openai.com/v1"),
            Self::CohereCommandRPlus => Some("https://api.cohere.ai/v1"),
            Self::AzureAIStudio => None, // Dynamic: https://{resource}.openai.azure.com/openai
            // Phase 2: Regional Providers
            Self::Sarvam => Some("https://api.sarvam.ai/v1"),
            Self::G42 => Some("https://api.g42cloud.com/v1"),
            Self::CohereEU => Some("https://api.cohere.ai/v1"), // Same API, EU region
            Self::AzureEU => None, // Dynamic: https://{resource}.openai.azure.com/openai
            Self::YandexGPT => Some("https://llm.api.cloud.yandex.net/foundationModels/v1"),
            Self::TencentHunyuan => Some("https://hunyuan.tencentcloudapi.com/v1"),
            Self::NAVERHyperCLOVA => Some("https://clovastudio.apigw.ntruss.com/v1"),
            Self::KakaoBrain => Some("https://api.kakaobrain.com/v1"),
            Self::SeaLLMs => Some("https://api.seallm.ai/v1"),
            Self::BaiduERNIE => Some("https://aip.baidubce.com/rpc/2.0/ai_custom/v1"),
            Self::SenseTime => Some("https://api.sensenova.cn/v1"),
            Self::BytePlus => Some("https://api.byteplus.com/v1"),
            // Phase 3: Multi-Modal Expansion
            Self::BlackForestLabs => Some("https://api.bfl.ml/v1"),
            Self::Recraft => Some("https://external.api.recraft.ai/v1"),
            Self::PlayHT => Some("https://api.play.ht/api/v2"),
            Self::AssemblyAI => Some("https://api.assemblyai.com/v2"),
            Self::Cartesia => Some("https://api.cartesia.ai/v1"),
            Self::AzureSpeech => None, // Dynamic: https://{region}.api.cognitive.microsoft.com/sts/v1.0
            Self::GoogleSpeech => Some("https://speech.googleapis.com/v1"),
            Self::HumeAI => Some("https://api.hume.ai/v0"),
        }
    }

    /// Check if this provider requires an API key
    pub fn requires_api_key(&self) -> bool {
        match self {
            Self::Generic | Self::LMStudio | Self::TGI | Self::Xinference | Self::LocalAI => false,
            Self::Cerebras | Self::OctoAI | Self::Sambanova => true,
            // All new cloud providers require API keys
            Self::Qwen | Self::Moonshot | Self::Baichuan | Self::MiniMax | Self::Yi => true,
            Self::Lepton | Self::Baseten | Self::Upstage | Self::Reka | Self::Jina => true,
            Self::Hyperbolic | Self::Novita | Self::FriendliAI | Self::Lambda | Self::NLPCloud => {
                true
            }
            Self::Nebius | Self::Scaleway | Self::OVHCloud | Self::AI71 | Self::Volcano => true,
            Self::RunPod | Self::Modal | Self::SiliconFlow => true,
            Self::FeatherlessAI | Self::Glhf | Self::InferenceNet | Self::CloudflareGateway => true,
            Self::Predibase | Self::Helicone | Self::AnyscaleV2 => true,
            Self::GroqWhisper | Self::TogetherTurbo | Self::FireworksFunction => true,
            Self::OpenAIRealtime | Self::CohereCommandRPlus | Self::AzureAIStudio => true,
            Self::LlamaCpp => false, // Local inference, no API key required
            // Phase 2: Regional providers (all require API key)
            Self::Sarvam | Self::G42 | Self::CohereEU | Self::AzureEU => true,
            Self::YandexGPT | Self::TencentHunyuan | Self::NAVERHyperCLOVA => true,
            Self::KakaoBrain
            | Self::SeaLLMs
            | Self::BaiduERNIE
            | Self::SenseTime
            | Self::BytePlus => true,
            // Phase 3: Multi-modal expansion (all require API key)
            Self::BlackForestLabs | Self::Recraft | Self::PlayHT | Self::AssemblyAI => true,
            Self::Cartesia | Self::AzureSpeech | Self::GoogleSpeech | Self::HumeAI => true,
        }
    }

    /// Get the provider name string
    pub fn name(&self) -> &'static str {
        match self {
            Self::Generic => "openai_compatible",
            Self::LMStudio => "lm_studio",
            Self::TGI => "tgi",
            Self::Xinference => "xinference",
            Self::LocalAI => "local_ai",
            Self::Cerebras => "cerebras",
            Self::OctoAI => "octoai",
            Self::Sambanova => "sambanova",
            Self::Qwen => "qwen",
            Self::Moonshot => "moonshot",
            Self::Baichuan => "baichuan",
            Self::MiniMax => "minimax",
            Self::Yi => "yi",
            Self::Lepton => "lepton",
            Self::Baseten => "baseten",
            Self::Upstage => "upstage",
            Self::Reka => "reka",
            Self::Jina => "jina",
            Self::Hyperbolic => "hyperbolic",
            Self::Novita => "novita",
            Self::FriendliAI => "friendliai",
            Self::Lambda => "lambda",
            Self::NLPCloud => "nlpcloud",
            Self::Nebius => "nebius",
            Self::Scaleway => "scaleway",
            Self::OVHCloud => "ovhcloud",
            Self::AI71 => "ai71",
            Self::Volcano => "volcano",
            Self::RunPod => "runpod",
            Self::Modal => "modal",
            Self::SiliconFlow => "siliconflow",
            Self::FeatherlessAI => "featherless_ai",
            Self::Glhf => "glhf",
            Self::InferenceNet => "inference_net",
            Self::CloudflareGateway => "cloudflare_gateway",
            Self::LlamaCpp => "llamacpp",
            Self::Predibase => "predibase",
            Self::Helicone => "helicone",
            Self::AnyscaleV2 => "anyscale_v2",
            Self::GroqWhisper => "groq_whisper",
            Self::TogetherTurbo => "together_turbo",
            Self::FireworksFunction => "fireworks_function",
            Self::OpenAIRealtime => "openai_realtime",
            Self::CohereCommandRPlus => "cohere_command_r_plus",
            Self::AzureAIStudio => "azure_ai_studio",
            // Phase 2: Regional providers
            Self::Sarvam => "sarvam",
            Self::G42 => "g42",
            Self::CohereEU => "cohere_eu",
            Self::AzureEU => "azure_eu",
            Self::YandexGPT => "yandex_gpt",
            Self::TencentHunyuan => "tencent_hunyuan",
            Self::NAVERHyperCLOVA => "naver_hyperclova",
            Self::KakaoBrain => "kakao_brain",
            Self::SeaLLMs => "seallms",
            Self::BaiduERNIE => "baidu_ernie",
            Self::SenseTime => "sensetime",
            Self::BytePlus => "byteplus",
            // Phase 3: Multi-modal expansion
            Self::BlackForestLabs => "black_forest_labs",
            Self::Recraft => "recraft",
            Self::PlayHT => "playht",
            Self::AssemblyAI => "assemblyai",
            Self::Cartesia => "cartesia",
            Self::AzureSpeech => "azure_speech",
            Self::GoogleSpeech => "google_speech",
            Self::HumeAI => "hume_ai",
        }
    }

    /// Check if this provider uses non-standard auth header
    /// Most providers use "Bearer {key}", but some use different formats
    pub fn auth_header_format(&self) -> &'static str {
        match self {
            Self::Baseten => "Api-Key", // Baseten uses "Api-Key {key}" instead of "Bearer {key}"
            _ => "Bearer",
        }
    }

    /// Check if this provider supports chat completions
    /// Some providers are embeddings-only
    pub fn supports_chat(&self) -> bool {
        match self {
            Self::Jina => false, // Jina is embeddings/reranking only
            _ => true,
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn test_default_base_urls() {
        assert_eq!(
            CompatibleProviderType::LMStudio.default_base_url(),
            Some("http://localhost:1234/v1")
        );
        assert_eq!(
            CompatibleProviderType::Cerebras.default_base_url(),
            Some("https://api.cerebras.ai/v1")
        );
    }

    #[test]
    fn test_default_base_urls_new_providers() {
        assert_eq!(
            CompatibleProviderType::Qwen.default_base_url(),
            Some("https://dashscope-intl.aliyuncs.com/compatible-mode/v1")
        );
        assert_eq!(
            CompatibleProviderType::Moonshot.default_base_url(),
            Some("https://api.moonshot.cn/v1")
        );
        assert_eq!(
            CompatibleProviderType::Upstage.default_base_url(),
            Some("https://api.upstage.ai/v1")
        );
        assert_eq!(
            CompatibleProviderType::Jina.default_base_url(),
            Some("https://api.jina.ai/v1")
        );
        // Lepton has no default (dynamic URL)
        assert_eq!(CompatibleProviderType::Lepton.default_base_url(), None);
    }

    #[test]
    fn test_requires_api_key() {
        assert!(!CompatibleProviderType::LMStudio.requires_api_key());
        assert!(!CompatibleProviderType::TGI.requires_api_key());
        assert!(CompatibleProviderType::Cerebras.requires_api_key());
        assert!(CompatibleProviderType::OctoAI.requires_api_key());
    }

    #[test]
    fn test_requires_api_key_new_providers() {
        // All new cloud providers require API keys
        assert!(CompatibleProviderType::Qwen.requires_api_key());
        assert!(CompatibleProviderType::Moonshot.requires_api_key());
        assert!(CompatibleProviderType::Baichuan.requires_api_key());
        assert!(CompatibleProviderType::MiniMax.requires_api_key());
        assert!(CompatibleProviderType::Yi.requires_api_key());
        assert!(CompatibleProviderType::Lepton.requires_api_key());
        assert!(CompatibleProviderType::Baseten.requires_api_key());
        assert!(CompatibleProviderType::Upstage.requires_api_key());
        assert!(CompatibleProviderType::Reka.requires_api_key());
        assert!(CompatibleProviderType::Jina.requires_api_key());
    }

    #[test]
    fn test_auth_header_format() {
        // Most providers use Bearer
        assert_eq!(CompatibleProviderType::Qwen.auth_header_format(), "Bearer");
        assert_eq!(
            CompatibleProviderType::Moonshot.auth_header_format(),
            "Bearer"
        );
        // Baseten uses Api-Key
        assert_eq!(
            CompatibleProviderType::Baseten.auth_header_format(),
            "Api-Key"
        );
    }

    #[test]
    fn test_supports_chat() {
        // Most providers support chat
        assert!(CompatibleProviderType::Qwen.supports_chat());
        assert!(CompatibleProviderType::Moonshot.supports_chat());
        assert!(CompatibleProviderType::Reka.supports_chat());
        // Jina is embeddings-only
        assert!(!CompatibleProviderType::Jina.supports_chat());
    }

    #[test]
    fn test_provider_names() {
        assert_eq!(CompatibleProviderType::Qwen.name(), "qwen");
        assert_eq!(CompatibleProviderType::Moonshot.name(), "moonshot");
        assert_eq!(CompatibleProviderType::Baseten.name(), "baseten");
        assert_eq!(CompatibleProviderType::Jina.name(), "jina");
    }
}
