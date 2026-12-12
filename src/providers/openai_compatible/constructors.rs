//! Named constructors for `OpenAICompatibleProvider` and the `parse_model_string` helper.

use anyhow::Result;

use super::provider_type::CompatibleProviderType;
use super::OpenAICompatibleProvider;

impl OpenAICompatibleProvider {
    /// Create for LM Studio
    pub fn lm_studio(base_url: Option<String>, model_id: String) -> Self {
        let base_url = base_url.unwrap_or_else(|| {
            CompatibleProviderType::LMStudio
                .default_base_url()
                .unwrap()
                .to_string()
        });
        Self::new(base_url, model_id, None, CompatibleProviderType::LMStudio)
    }

    /// Create for Text Generation Inference (TGI)
    pub fn tgi(base_url: Option<String>, model_id: String) -> Self {
        let base_url = base_url.unwrap_or_else(|| {
            CompatibleProviderType::TGI
                .default_base_url()
                .unwrap()
                .to_string()
        });
        Self::new(base_url, model_id, None, CompatibleProviderType::TGI)
    }

    /// Create for Xinference
    pub fn xinference(base_url: Option<String>, model_id: String) -> Self {
        let base_url = base_url.unwrap_or_else(|| {
            CompatibleProviderType::Xinference
                .default_base_url()
                .unwrap()
                .to_string()
        });
        Self::new(base_url, model_id, None, CompatibleProviderType::Xinference)
    }

    /// Create for Cerebras
    pub fn cerebras(api_key: String, model_id: String) -> Self {
        let base_url = CompatibleProviderType::Cerebras
            .default_base_url()
            .unwrap()
            .to_string();
        Self::new(
            base_url,
            model_id,
            Some(api_key),
            CompatibleProviderType::Cerebras,
        )
    }

    /// Create for OctoAI
    pub fn octoai(api_key: String, model_id: String) -> Self {
        let base_url = CompatibleProviderType::OctoAI
            .default_base_url()
            .unwrap()
            .to_string();
        Self::new(
            base_url,
            model_id,
            Some(api_key),
            CompatibleProviderType::OctoAI,
        )
    }

    /// Create for Sambanova
    pub fn sambanova(api_key: String, model_id: String) -> Self {
        let base_url = CompatibleProviderType::Sambanova
            .default_base_url()
            .unwrap()
            .to_string();
        Self::new(
            base_url,
            model_id,
            Some(api_key),
            CompatibleProviderType::Sambanova,
        )
    }

    /// Create for Alibaba Qwen (DashScope)
    pub fn qwen(api_key: String, model_id: String) -> Self {
        let base_url = CompatibleProviderType::Qwen
            .default_base_url()
            .unwrap()
            .to_string();
        Self::new(
            base_url,
            model_id,
            Some(api_key),
            CompatibleProviderType::Qwen,
        )
    }

    /// Create for Moonshot AI (Kimi)
    pub fn moonshot(api_key: String, model_id: String) -> Self {
        let base_url = CompatibleProviderType::Moonshot
            .default_base_url()
            .unwrap()
            .to_string();
        Self::new(
            base_url,
            model_id,
            Some(api_key),
            CompatibleProviderType::Moonshot,
        )
    }

    /// Create for Baichuan AI
    pub fn baichuan(api_key: String, model_id: String) -> Self {
        let base_url = CompatibleProviderType::Baichuan
            .default_base_url()
            .unwrap()
            .to_string();
        Self::new(
            base_url,
            model_id,
            Some(api_key),
            CompatibleProviderType::Baichuan,
        )
    }

    /// Create for MiniMax AI
    pub fn minimax(api_key: String, model_id: String) -> Self {
        let base_url = CompatibleProviderType::MiniMax
            .default_base_url()
            .unwrap()
            .to_string();
        Self::new(
            base_url,
            model_id,
            Some(api_key),
            CompatibleProviderType::MiniMax,
        )
    }

    /// Create for 01.AI Yi
    pub fn yi(api_key: String, model_id: String) -> Self {
        let base_url = CompatibleProviderType::Yi
            .default_base_url()
            .unwrap()
            .to_string();
        Self::new(
            base_url,
            model_id,
            Some(api_key),
            CompatibleProviderType::Yi,
        )
    }

    /// Create for Lepton AI
    /// Note: Lepton uses dynamic URLs based on model name: https://{model}.lepton.run/api/v1
    pub fn lepton(api_key: String, model_id: String, api_base: Option<String>) -> Self {
        let base_url = api_base.unwrap_or_else(|| {
            // Construct URL from model name, e.g., llama-3.1-70b -> https://llama-3.1-70b.lepton.run/api/v1
            format!("https://{}.lepton.run/api/v1", model_id)
        });
        Self::new(
            base_url,
            model_id,
            Some(api_key),
            CompatibleProviderType::Lepton,
        )
    }

    /// Create for Baseten
    /// Note: Baseten uses "Api-Key" auth header instead of "Bearer"
    pub fn baseten(api_key: String, model_id: String) -> Self {
        let base_url = CompatibleProviderType::Baseten
            .default_base_url()
            .unwrap()
            .to_string();
        Self::new(
            base_url,
            model_id,
            Some(api_key),
            CompatibleProviderType::Baseten,
        )
    }

    /// Create for Upstage (Solar models)
    pub fn upstage(api_key: String, model_id: String) -> Self {
        let base_url = CompatibleProviderType::Upstage
            .default_base_url()
            .unwrap()
            .to_string();
        Self::new(
            base_url,
            model_id,
            Some(api_key),
            CompatibleProviderType::Upstage,
        )
    }

    /// Create for Reka AI
    pub fn reka(api_key: String, model_id: String) -> Self {
        let base_url = CompatibleProviderType::Reka
            .default_base_url()
            .unwrap()
            .to_string();
        Self::new(
            base_url,
            model_id,
            Some(api_key),
            CompatibleProviderType::Reka,
        )
    }

    /// Create for Jina AI (embeddings/reranking only)
    /// Note: Jina does not support chat completions, only embeddings and reranking
    pub fn jina(api_key: String, model_id: String) -> Self {
        let base_url = CompatibleProviderType::Jina
            .default_base_url()
            .unwrap()
            .to_string();
        Self::new(
            base_url,
            model_id,
            Some(api_key),
            CompatibleProviderType::Jina,
        )
    }

    /// Create for Hyperbolic (decentralized inference)
    pub fn hyperbolic(api_key: String, model_id: String) -> Self {
        let base_url = CompatibleProviderType::Hyperbolic
            .default_base_url()
            .unwrap()
            .to_string();
        Self::new(
            base_url,
            model_id,
            Some(api_key),
            CompatibleProviderType::Hyperbolic,
        )
    }

    /// Create for Novita AI (multi-model platform)
    pub fn novita(api_key: String, model_id: String) -> Self {
        let base_url = CompatibleProviderType::Novita
            .default_base_url()
            .unwrap()
            .to_string();
        Self::new(
            base_url,
            model_id,
            Some(api_key),
            CompatibleProviderType::Novita,
        )
    }

    /// Create for FriendliAI (optimized inference)
    pub fn friendliai(api_key: String, model_id: String) -> Self {
        let base_url = CompatibleProviderType::FriendliAI
            .default_base_url()
            .unwrap()
            .to_string();
        Self::new(
            base_url,
            model_id,
            Some(api_key),
            CompatibleProviderType::FriendliAI,
        )
    }

    /// Create for Lambda AI (Lambda Labs)
    pub fn lambda(api_key: String, model_id: String) -> Self {
        let base_url = CompatibleProviderType::Lambda
            .default_base_url()
            .unwrap()
            .to_string();
        Self::new(
            base_url,
            model_id,
            Some(api_key),
            CompatibleProviderType::Lambda,
        )
    }

    /// Create for NLP Cloud
    pub fn nlpcloud(api_key: String, model_id: String) -> Self {
        let base_url = CompatibleProviderType::NLPCloud
            .default_base_url()
            .unwrap()
            .to_string();
        Self::new(
            base_url,
            model_id,
            Some(api_key),
            CompatibleProviderType::NLPCloud,
        )
    }

    /// Create for Nebius AI Studio (European cloud)
    pub fn nebius(api_key: String, model_id: String) -> Self {
        let base_url = CompatibleProviderType::Nebius
            .default_base_url()
            .unwrap()
            .to_string();
        Self::new(
            base_url,
            model_id,
            Some(api_key),
            CompatibleProviderType::Nebius,
        )
    }

    /// Create for Scaleway Generative APIs (French cloud)
    pub fn scaleway(api_key: String, model_id: String) -> Self {
        let base_url = CompatibleProviderType::Scaleway
            .default_base_url()
            .unwrap()
            .to_string();
        Self::new(
            base_url,
            model_id,
            Some(api_key),
            CompatibleProviderType::Scaleway,
        )
    }

    /// Create for OVHCloud AI Endpoints (European cloud)
    pub fn ovhcloud(api_key: String, model_id: String) -> Self {
        let base_url = CompatibleProviderType::OVHCloud
            .default_base_url()
            .unwrap()
            .to_string();
        Self::new(
            base_url,
            model_id,
            Some(api_key),
            CompatibleProviderType::OVHCloud,
        )
    }

    /// Create for AI71 (UAE-based LLM provider - Falcon models)
    pub fn ai71(api_key: String, model_id: String) -> Self {
        let base_url = CompatibleProviderType::AI71
            .default_base_url()
            .unwrap()
            .to_string();
        Self::new(
            base_url,
            model_id,
            Some(api_key),
            CompatibleProviderType::AI71,
        )
    }

    /// Create for Volcano Engine (ByteDance cloud)
    pub fn volcano(api_key: String, model_id: String) -> Self {
        let base_url = CompatibleProviderType::Volcano
            .default_base_url()
            .unwrap()
            .to_string();
        Self::new(
            base_url,
            model_id,
            Some(api_key),
            CompatibleProviderType::Volcano,
        )
    }

    /// Create for RunPod Serverless
    /// Note: RunPod uses dynamic URLs based on endpoint ID
    pub fn runpod(api_key: String, model_id: String, endpoint_id: String) -> Self {
        let base_url = format!("https://api.runpod.ai/v2/{}/openai/v1", endpoint_id);
        Self::new(
            base_url,
            model_id,
            Some(api_key),
            CompatibleProviderType::RunPod,
        )
    }

    /// Create for Modal serverless ML
    /// Note: Modal uses dynamic URLs based on deployment
    pub fn modal(api_key: String, model_id: String, api_base: String) -> Self {
        Self::new(
            api_base,
            model_id,
            Some(api_key),
            CompatibleProviderType::Modal,
        )
    }

    /// Create for SiliconFlow (Chinese inference platform)
    pub fn siliconflow(api_key: String, model_id: String) -> Self {
        let base_url = CompatibleProviderType::SiliconFlow
            .default_base_url()
            .unwrap()
            .to_string();
        Self::new(
            base_url,
            model_id,
            Some(api_key),
            CompatibleProviderType::SiliconFlow,
        )
    }

    /// Create for Featherless AI (open-source model hosting)
    pub fn featherless_ai(api_key: String, model_id: String) -> Self {
        let base_url = CompatibleProviderType::FeatherlessAI
            .default_base_url()
            .unwrap()
            .to_string();
        Self::new(
            base_url,
            model_id,
            Some(api_key),
            CompatibleProviderType::FeatherlessAI,
        )
    }

    /// Create for Glhf.chat (open-source model hosting)
    pub fn glhf(api_key: String, model_id: String) -> Self {
        let base_url = CompatibleProviderType::Glhf
            .default_base_url()
            .unwrap()
            .to_string();
        Self::new(
            base_url,
            model_id,
            Some(api_key),
            CompatibleProviderType::Glhf,
        )
    }

    /// Create for Inference.net (serverless GPU inference)
    pub fn inference_net(api_key: String, model_id: String) -> Self {
        let base_url = CompatibleProviderType::InferenceNet
            .default_base_url()
            .unwrap()
            .to_string();
        Self::new(
            base_url,
            model_id,
            Some(api_key),
            CompatibleProviderType::InferenceNet,
        )
    }

    /// Create for Cloudflare AI Gateway
    /// Note: Requires account_id and gateway_slug for the URL
    pub fn cloudflare_gateway(
        api_key: String,
        model_id: String,
        account_id: String,
        gateway_slug: String,
    ) -> Self {
        let base_url = format!(
            "https://gateway.ai.cloudflare.com/v1/{}/{}/openai",
            account_id, gateway_slug
        );
        Self::new(
            base_url,
            model_id,
            Some(api_key),
            CompatibleProviderType::CloudflareGateway,
        )
    }

    /// Create for LlamaCpp Server (local inference)
    pub fn llamacpp(base_url: Option<String>, model_id: String) -> Self {
        let base_url = base_url.unwrap_or_else(|| {
            CompatibleProviderType::LlamaCpp
                .default_base_url()
                .unwrap()
                .to_string()
        });
        Self::new(base_url, model_id, None, CompatibleProviderType::LlamaCpp)
    }

    /// Create for Predibase (LoRA fine-tuning)
    pub fn predibase(api_key: String, model_id: String) -> Self {
        let base_url = CompatibleProviderType::Predibase
            .default_base_url()
            .unwrap()
            .to_string();
        Self::new(
            base_url,
            model_id,
            Some(api_key),
            CompatibleProviderType::Predibase,
        )
    }

    /// Create for Helicone (observability gateway)
    /// Note: Helicone proxies to other providers, requires base_url
    pub fn helicone(api_key: String, model_id: String, base_url: String) -> Self {
        Self::new(
            base_url,
            model_id,
            Some(api_key),
            CompatibleProviderType::Helicone,
        )
    }

    /// Create for Anyscale Endpoints v2
    pub fn anyscale_v2(api_key: String, model_id: String) -> Self {
        let base_url = CompatibleProviderType::AnyscaleV2
            .default_base_url()
            .unwrap()
            .to_string();
        Self::new(
            base_url,
            model_id,
            Some(api_key),
            CompatibleProviderType::AnyscaleV2,
        )
    }

    /// Create for Groq Whisper (audio transcription)
    pub fn groq_whisper(api_key: String, model_id: String) -> Self {
        let base_url = CompatibleProviderType::GroqWhisper
            .default_base_url()
            .unwrap()
            .to_string();
        Self::new(
            base_url,
            model_id,
            Some(api_key),
            CompatibleProviderType::GroqWhisper,
        )
    }

    /// Create for Together AI Turbo
    pub fn together_turbo(api_key: String, model_id: String) -> Self {
        let base_url = CompatibleProviderType::TogetherTurbo
            .default_base_url()
            .unwrap()
            .to_string();
        Self::new(
            base_url,
            model_id,
            Some(api_key),
            CompatibleProviderType::TogetherTurbo,
        )
    }

    /// Create for Fireworks Function (function calling)
    pub fn fireworks_function(api_key: String, model_id: String) -> Self {
        let base_url = CompatibleProviderType::FireworksFunction
            .default_base_url()
            .unwrap()
            .to_string();
        Self::new(
            base_url,
            model_id,
            Some(api_key),
            CompatibleProviderType::FireworksFunction,
        )
    }

    /// Create for OpenAI Realtime API
    pub fn openai_realtime(api_key: String, model_id: String) -> Self {
        let base_url = CompatibleProviderType::OpenAIRealtime
            .default_base_url()
            .unwrap()
            .to_string();
        Self::new(
            base_url,
            model_id,
            Some(api_key),
            CompatibleProviderType::OpenAIRealtime,
        )
    }

    /// Create for Cohere Command R+
    pub fn cohere_command_r_plus(api_key: String, model_id: String) -> Self {
        let base_url = CompatibleProviderType::CohereCommandRPlus
            .default_base_url()
            .unwrap()
            .to_string();
        Self::new(
            base_url,
            model_id,
            Some(api_key),
            CompatibleProviderType::CohereCommandRPlus,
        )
    }

    /// Create for Azure AI Studio
    /// Note: Requires resource name for the URL
    pub fn azure_ai_studio(api_key: String, model_id: String, resource: String) -> Self {
        let base_url = format!("https://{}.openai.azure.com/openai", resource);
        Self::new(
            base_url,
            model_id,
            Some(api_key),
            CompatibleProviderType::AzureAIStudio,
        )
    }

    // Phase 2: Regional Providers

    /// Create for Sarvam.ai (Indian languages)
    pub fn sarvam(api_key: String, model_id: String) -> Self {
        let base_url = CompatibleProviderType::Sarvam
            .default_base_url()
            .unwrap()
            .to_string();
        Self::new(
            base_url,
            model_id,
            Some(api_key),
            CompatibleProviderType::Sarvam,
        )
    }

    /// Create for G42 AI (UAE sovereign cloud)
    pub fn g42(api_key: String, model_id: String) -> Self {
        let base_url = CompatibleProviderType::G42
            .default_base_url()
            .unwrap()
            .to_string();
        Self::new(
            base_url,
            model_id,
            Some(api_key),
            CompatibleProviderType::G42,
        )
    }

    /// Create for Cohere EU (EU data residency)
    pub fn cohere_eu(api_key: String, model_id: String) -> Self {
        let base_url = CompatibleProviderType::CohereEU
            .default_base_url()
            .unwrap()
            .to_string();
        Self::new(
            base_url,
            model_id,
            Some(api_key),
            CompatibleProviderType::CohereEU,
        )
    }

    /// Create for Azure EU (EU Azure endpoints)
    pub fn azure_eu(api_key: String, model_id: String, resource: String) -> Self {
        let base_url = format!("https://{}.openai.azure.com/openai", resource);
        Self::new(
            base_url,
            model_id,
            Some(api_key),
            CompatibleProviderType::AzureEU,
        )
    }

    /// Create for Yandex GPT (Russian language)
    pub fn yandex_gpt(api_key: String, model_id: String) -> Self {
        let base_url = CompatibleProviderType::YandexGPT
            .default_base_url()
            .unwrap()
            .to_string();
        Self::new(
            base_url,
            model_id,
            Some(api_key),
            CompatibleProviderType::YandexGPT,
        )
    }

    /// Create for Tencent Hunyuan (Chinese cloud)
    pub fn tencent_hunyuan(api_key: String, model_id: String) -> Self {
        let base_url = CompatibleProviderType::TencentHunyuan
            .default_base_url()
            .unwrap()
            .to_string();
        Self::new(
            base_url,
            model_id,
            Some(api_key),
            CompatibleProviderType::TencentHunyuan,
        )
    }

    /// Create for NAVER HyperCLOVA (Korean language)
    pub fn naver_hyperclova(api_key: String, model_id: String) -> Self {
        let base_url = CompatibleProviderType::NAVERHyperCLOVA
            .default_base_url()
            .unwrap()
            .to_string();
        Self::new(
            base_url,
            model_id,
            Some(api_key),
            CompatibleProviderType::NAVERHyperCLOVA,
        )
    }

    /// Create for Kakao Brain (Korean AI)
    pub fn kakao_brain(api_key: String, model_id: String) -> Self {
        let base_url = CompatibleProviderType::KakaoBrain
            .default_base_url()
            .unwrap()
            .to_string();
        Self::new(
            base_url,
            model_id,
            Some(api_key),
            CompatibleProviderType::KakaoBrain,
        )
    }

    /// Create for SeaLLMs (Southeast Asian languages)
    pub fn seallms(api_key: String, model_id: String) -> Self {
        let base_url = CompatibleProviderType::SeaLLMs
            .default_base_url()
            .unwrap()
            .to_string();
        Self::new(
            base_url,
            model_id,
            Some(api_key),
            CompatibleProviderType::SeaLLMs,
        )
    }

    /// Create for Baidu ERNIE (Chinese - enhanced)
    pub fn baidu_ernie(api_key: String, model_id: String) -> Self {
        let base_url = CompatibleProviderType::BaiduERNIE
            .default_base_url()
            .unwrap()
            .to_string();
        Self::new(
            base_url,
            model_id,
            Some(api_key),
            CompatibleProviderType::BaiduERNIE,
        )
    }

    /// Create for SenseTime (Chinese vision + LLM)
    pub fn sensetime(api_key: String, model_id: String) -> Self {
        let base_url = CompatibleProviderType::SenseTime
            .default_base_url()
            .unwrap()
            .to_string();
        Self::new(
            base_url,
            model_id,
            Some(api_key),
            CompatibleProviderType::SenseTime,
        )
    }

    /// Create for BytePlus (ByteDance international)
    pub fn byteplus(api_key: String, model_id: String) -> Self {
        let base_url = CompatibleProviderType::BytePlus
            .default_base_url()
            .unwrap()
            .to_string();
        Self::new(
            base_url,
            model_id,
            Some(api_key),
            CompatibleProviderType::BytePlus,
        )
    }

    // Phase 3: Multi-Modal Expansion

    /// Create for Black Forest Labs (FLUX image generation)
    pub fn black_forest_labs(api_key: String, model_id: String) -> Self {
        let base_url = CompatibleProviderType::BlackForestLabs
            .default_base_url()
            .unwrap()
            .to_string();
        Self::new(
            base_url,
            model_id,
            Some(api_key),
            CompatibleProviderType::BlackForestLabs,
        )
    }

    /// Create for Recraft (design-focused image generation)
    pub fn recraft(api_key: String, model_id: String) -> Self {
        let base_url = CompatibleProviderType::Recraft
            .default_base_url()
            .unwrap()
            .to_string();
        Self::new(
            base_url,
            model_id,
            Some(api_key),
            CompatibleProviderType::Recraft,
        )
    }

    /// Create for PlayHT (text-to-speech)
    pub fn playht(api_key: String, model_id: String) -> Self {
        let base_url = CompatibleProviderType::PlayHT
            .default_base_url()
            .unwrap()
            .to_string();
        Self::new(
            base_url,
            model_id,
            Some(api_key),
            CompatibleProviderType::PlayHT,
        )
    }

    /// Create for AssemblyAI (speech-to-text)
    pub fn assemblyai(api_key: String, model_id: String) -> Self {
        let base_url = CompatibleProviderType::AssemblyAI
            .default_base_url()
            .unwrap()
            .to_string();
        Self::new(
            base_url,
            model_id,
            Some(api_key),
            CompatibleProviderType::AssemblyAI,
        )
    }

    /// Create for Cartesia (low-latency TTS)
    pub fn cartesia(api_key: String, model_id: String) -> Self {
        let base_url = CompatibleProviderType::Cartesia
            .default_base_url()
            .unwrap()
            .to_string();
        Self::new(
            base_url,
            model_id,
            Some(api_key),
            CompatibleProviderType::Cartesia,
        )
    }

    /// Create for Azure Speech Services
    pub fn azure_speech(api_key: String, model_id: String, region: String) -> Self {
        let base_url = format!("https://{}.api.cognitive.microsoft.com", region);
        Self::new(
            base_url,
            model_id,
            Some(api_key),
            CompatibleProviderType::AzureSpeech,
        )
    }

    /// Create for Google Cloud Speech
    pub fn google_speech(api_key: String, model_id: String) -> Self {
        let base_url = CompatibleProviderType::GoogleSpeech
            .default_base_url()
            .unwrap()
            .to_string();
        Self::new(
            base_url,
            model_id,
            Some(api_key),
            CompatibleProviderType::GoogleSpeech,
        )
    }

    /// Create for Hume AI (emotionally intelligent AI)
    pub fn hume_ai(api_key: String, model_id: String) -> Self {
        let base_url = CompatibleProviderType::HumeAI
            .default_base_url()
            .unwrap()
            .to_string();
        Self::new(
            base_url,
            model_id,
            Some(api_key),
            CompatibleProviderType::HumeAI,
        )
    }

    /// Parse model string to extract provider type and model ID
    pub(crate) fn parse_model_string(model: &str) -> Result<(CompatibleProviderType, String)> {
        let prefixes = [
            // Original providers
            ("lm_studio/", CompatibleProviderType::LMStudio),
            ("lmstudio/", CompatibleProviderType::LMStudio),
            ("tgi/", CompatibleProviderType::TGI),
            ("xinference/", CompatibleProviderType::Xinference),
            ("local_ai/", CompatibleProviderType::LocalAI),
            ("localai/", CompatibleProviderType::LocalAI),
            ("cerebras/", CompatibleProviderType::Cerebras),
            ("octoai/", CompatibleProviderType::OctoAI),
            ("sambanova/", CompatibleProviderType::Sambanova),
            ("openai_compatible/", CompatibleProviderType::Generic),
            // Chinese LLM providers
            ("qwen/", CompatibleProviderType::Qwen),
            ("dashscope/", CompatibleProviderType::Qwen), // Alias for Qwen
            ("moonshot/", CompatibleProviderType::Moonshot),
            ("kimi/", CompatibleProviderType::Moonshot), // Alias for Moonshot
            ("baichuan/", CompatibleProviderType::Baichuan),
            ("minimax/", CompatibleProviderType::MiniMax),
            ("yi/", CompatibleProviderType::Yi),
            ("01ai/", CompatibleProviderType::Yi), // Alias for Yi
            // Inference platforms
            ("lepton/", CompatibleProviderType::Lepton),
            ("baseten/", CompatibleProviderType::Baseten),
            ("upstage/", CompatibleProviderType::Upstage),
            ("solar/", CompatibleProviderType::Upstage), // Alias for Upstage
            // Cloud APIs
            ("reka/", CompatibleProviderType::Reka),
            ("jina/", CompatibleProviderType::Jina),
            ("jina_ai/", CompatibleProviderType::Jina), // Alias for Jina
            // Additional cloud providers
            ("hyperbolic/", CompatibleProviderType::Hyperbolic),
            ("novita/", CompatibleProviderType::Novita),
            ("friendliai/", CompatibleProviderType::FriendliAI),
            ("friendli/", CompatibleProviderType::FriendliAI), // Alias
            ("lambda/", CompatibleProviderType::Lambda),
            ("lambdalabs/", CompatibleProviderType::Lambda), // Alias
            ("nlpcloud/", CompatibleProviderType::NLPCloud),
            ("nlp_cloud/", CompatibleProviderType::NLPCloud), // Alias
            // European & Regional clouds
            ("nebius/", CompatibleProviderType::Nebius),
            ("scaleway/", CompatibleProviderType::Scaleway),
            ("ovhcloud/", CompatibleProviderType::OVHCloud),
            ("ovh/", CompatibleProviderType::OVHCloud), // Alias
            ("ai71/", CompatibleProviderType::AI71),
            ("falcon/", CompatibleProviderType::AI71), // Alias for AI71 (Falcon models)
            ("volcano/", CompatibleProviderType::Volcano),
            ("volces/", CompatibleProviderType::Volcano), // Alias
            ("bytedance/", CompatibleProviderType::Volcano), // Alias
            // GPU cloud platforms
            ("runpod/", CompatibleProviderType::RunPod),
            ("modal/", CompatibleProviderType::Modal),
            // Chinese inference platforms
            ("siliconflow/", CompatibleProviderType::SiliconFlow),
            ("silicon_flow/", CompatibleProviderType::SiliconFlow), // Alias
            // Quick-win providers (Phase 1)
            ("featherless/", CompatibleProviderType::FeatherlessAI),
            ("featherless_ai/", CompatibleProviderType::FeatherlessAI),
            ("glhf/", CompatibleProviderType::Glhf),
            ("inference_net/", CompatibleProviderType::InferenceNet),
            ("inferencenet/", CompatibleProviderType::InferenceNet), // Alias
            (
                "cloudflare_gateway/",
                CompatibleProviderType::CloudflareGateway,
            ),
            ("cf_gateway/", CompatibleProviderType::CloudflareGateway), // Alias
            ("llamacpp/", CompatibleProviderType::LlamaCpp),
            ("llama_cpp/", CompatibleProviderType::LlamaCpp), // Alias
            ("llama.cpp/", CompatibleProviderType::LlamaCpp), // Alias
            ("predibase/", CompatibleProviderType::Predibase),
            ("helicone/", CompatibleProviderType::Helicone),
            ("anyscale_v2/", CompatibleProviderType::AnyscaleV2),
            ("anyscale2/", CompatibleProviderType::AnyscaleV2), // Alias
            ("groq_whisper/", CompatibleProviderType::GroqWhisper),
            ("together_turbo/", CompatibleProviderType::TogetherTurbo),
            (
                "fireworks_function/",
                CompatibleProviderType::FireworksFunction,
            ),
            ("openai_realtime/", CompatibleProviderType::OpenAIRealtime),
            (
                "cohere_command_r_plus/",
                CompatibleProviderType::CohereCommandRPlus,
            ),
            ("cohere_r_plus/", CompatibleProviderType::CohereCommandRPlus), // Alias
            ("azure_ai_studio/", CompatibleProviderType::AzureAIStudio),
            // Phase 2: Regional providers
            ("sarvam/", CompatibleProviderType::Sarvam),
            ("sarvam_ai/", CompatibleProviderType::Sarvam), // Alias
            ("g42/", CompatibleProviderType::G42),
            ("g42_ai/", CompatibleProviderType::G42), // Alias
            ("cohere_eu/", CompatibleProviderType::CohereEU),
            ("azure_eu/", CompatibleProviderType::AzureEU),
            ("yandex_gpt/", CompatibleProviderType::YandexGPT),
            ("yandex/", CompatibleProviderType::YandexGPT), // Alias
            ("tencent_hunyuan/", CompatibleProviderType::TencentHunyuan),
            ("hunyuan/", CompatibleProviderType::TencentHunyuan), // Alias
            ("naver_hyperclova/", CompatibleProviderType::NAVERHyperCLOVA),
            ("hyperclova/", CompatibleProviderType::NAVERHyperCLOVA), // Alias
            ("kakao_brain/", CompatibleProviderType::KakaoBrain),
            ("kakao/", CompatibleProviderType::KakaoBrain), // Alias
            ("seallms/", CompatibleProviderType::SeaLLMs),
            ("sea_llms/", CompatibleProviderType::SeaLLMs), // Alias
            ("baidu_ernie/", CompatibleProviderType::BaiduERNIE),
            ("ernie_bot/", CompatibleProviderType::BaiduERNIE), // Alias
            ("sensetime/", CompatibleProviderType::SenseTime),
            ("sensenova/", CompatibleProviderType::SenseTime), // Alias
            ("byteplus/", CompatibleProviderType::BytePlus),
            // Phase 3: Multi-modal expansion
            (
                "black_forest_labs/",
                CompatibleProviderType::BlackForestLabs,
            ),
            ("bfl/", CompatibleProviderType::BlackForestLabs), // Alias
            ("recraft/", CompatibleProviderType::Recraft),
            ("playht/", CompatibleProviderType::PlayHT),
            ("play_ht/", CompatibleProviderType::PlayHT), // Alias
            ("assemblyai/", CompatibleProviderType::AssemblyAI),
            ("assembly_ai/", CompatibleProviderType::AssemblyAI), // Alias
            ("cartesia/", CompatibleProviderType::Cartesia),
            ("azure_speech/", CompatibleProviderType::AzureSpeech),
            ("google_speech/", CompatibleProviderType::GoogleSpeech),
            ("gcp_speech/", CompatibleProviderType::GoogleSpeech), // Alias
            ("hume_ai/", CompatibleProviderType::HumeAI),
            ("hume/", CompatibleProviderType::HumeAI), // Alias
        ];

        for (prefix, provider_type) in prefixes {
            if let Some(model_id) = model.strip_prefix(prefix) {
                return Ok((provider_type, model_id.to_string()));
            }
        }

        // Default to generic with the whole string as model ID
        Ok((CompatibleProviderType::Generic, model.to_string()))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn test_parse_model_string() {
        let (provider, model) =
            OpenAICompatibleProvider::parse_model_string("lm_studio/llama-3").unwrap();
        assert_eq!(provider, CompatibleProviderType::LMStudio);
        assert_eq!(model, "llama-3");

        let (provider, model) =
            OpenAICompatibleProvider::parse_model_string("cerebras/llama3.1-8b").unwrap();
        assert_eq!(provider, CompatibleProviderType::Cerebras);
        assert_eq!(model, "llama3.1-8b");

        let (provider, model) =
            OpenAICompatibleProvider::parse_model_string("tgi/meta-llama/Llama-2-7b").unwrap();
        assert_eq!(provider, CompatibleProviderType::TGI);
        assert_eq!(model, "meta-llama/Llama-2-7b");
    }

    #[test]
    fn test_parse_model_string_new_providers() {
        // Chinese LLM providers
        let (provider, model) =
            OpenAICompatibleProvider::parse_model_string("qwen/qwen-plus").unwrap();
        assert_eq!(provider, CompatibleProviderType::Qwen);
        assert_eq!(model, "qwen-plus");

        let (provider, model) =
            OpenAICompatibleProvider::parse_model_string("moonshot/moonshot-v1-128k").unwrap();
        assert_eq!(provider, CompatibleProviderType::Moonshot);
        assert_eq!(model, "moonshot-v1-128k");

        // Alias test
        let (provider, model) =
            OpenAICompatibleProvider::parse_model_string("kimi/kimi-chat").unwrap();
        assert_eq!(provider, CompatibleProviderType::Moonshot);
        assert_eq!(model, "kimi-chat");

        let (provider, model) =
            OpenAICompatibleProvider::parse_model_string("minimax/abab6.5-chat").unwrap();
        assert_eq!(provider, CompatibleProviderType::MiniMax);
        assert_eq!(model, "abab6.5-chat");

        // Inference platforms
        let (provider, model) =
            OpenAICompatibleProvider::parse_model_string("lepton/llama-3.1-70b").unwrap();
        assert_eq!(provider, CompatibleProviderType::Lepton);
        assert_eq!(model, "llama-3.1-70b");

        let (provider, model) =
            OpenAICompatibleProvider::parse_model_string("upstage/solar-pro3").unwrap();
        assert_eq!(provider, CompatibleProviderType::Upstage);
        assert_eq!(model, "solar-pro3");

        // Cloud APIs
        let (provider, model) =
            OpenAICompatibleProvider::parse_model_string("jina/jina-embeddings-v3").unwrap();
        assert_eq!(provider, CompatibleProviderType::Jina);
        assert_eq!(model, "jina-embeddings-v3");
    }
}
