use serde::{Deserialize, Serialize};

#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize)]
pub enum TtsModelId {
    #[default]
    #[serde(rename = "gemini-3.8-flash-lite-tts")]
    Gemini38FlashLiteTts,
    #[serde(rename = "gemini-3.8-flash-tts")]
    Gemini38FlashTts,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize)]
pub enum TtsVoiceName {
    #[default]
    Kore,
    Puck,
    Charon,
    Fenrir,
    Aoede,
    Leda,
    Orus,
    Zephyr,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct TtsSynthesizeRequest {
    pub project_root: String,
    pub text: String,
    #[serde(default)]
    pub model: TtsModelId,
    #[serde(default)]
    pub voice: TtsVoiceName,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub style_prompt: Option<String>,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct TtsSynthesizeResponse {
    pub audio_path: String,
    pub relative_path: String,
    pub duration_sec: f64,
    pub waveform_peaks: Vec<f32>,
    pub cached: bool,
    pub chunks_count: usize,
    pub model: TtsModelId,
    pub voice: TtsVoiceName,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct TtsQuotaStatus {
    pub date: String,
    pub requests_today: u32,
    pub cache_hits_today: u32,
    pub estimated_limit: u32,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub last_error: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub rate_limit_retry_after_sec: Option<u64>,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum TtsKeySource {
    None,
    Env,
    SecretsFile,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct TtsApiKeyStatus {
    pub configured: bool,
    pub source: TtsKeySource,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub masked_key: Option<String>,
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn tts_model_and_voice_exact_serialization() {
        assert_eq!(
            serde_json::to_string(&TtsModelId::Gemini38FlashLiteTts).unwrap(),
            "\"gemini-3.8-flash-lite-tts\""
        );
        assert_eq!(
            serde_json::to_string(&TtsModelId::Gemini38FlashTts).unwrap(),
            "\"gemini-3.8-flash-tts\""
        );
        assert_eq!(
            serde_json::to_string(&TtsVoiceName::Kore).unwrap(),
            "\"Kore\""
        );
        assert_eq!(
            serde_json::to_string(&TtsVoiceName::Zephyr).unwrap(),
            "\"Zephyr\""
        );
    }

    #[test]
    fn tts_request_response_and_status_round_trip() {
        let req = TtsSynthesizeRequest {
            project_root: "/tmp/proj".to_string(),
            text: "Hello <short pause> world!".to_string(),
            model: TtsModelId::Gemini38FlashLiteTts,
            voice: TtsVoiceName::Aoede,
            style_prompt: Some("crisp narrator".to_string()),
        };

        let val = serde_json::to_value(&req).unwrap();
        assert_eq!(val["projectRoot"], "/tmp/proj");
        assert_eq!(val["model"], "gemini-3.8-flash-lite-tts");
        assert_eq!(val["voice"], "Aoede");
        assert_eq!(val["stylePrompt"], "crisp narrator");

        let decoded: TtsSynthesizeRequest = serde_json::from_value(val).unwrap();
        assert_eq!(req, decoded);

        let key_status = TtsApiKeyStatus {
            configured: true,
            source: TtsKeySource::SecretsFile,
            masked_key: Some("AIza...1234".to_string()),
        };
        let key_val = serde_json::to_value(&key_status).unwrap();
        assert_eq!(key_val["source"], "secrets_file");
        assert_eq!(key_val["maskedKey"], "AIza...1234");

        let resp = TtsSynthesizeResponse {
            audio_path: "/tmp/proj/.cache/tts/abc.wav".to_string(),
            relative_path: ".cache/tts/abc.wav".to_string(),
            duration_sec: 3.42,
            waveform_peaks: vec![0.0, 0.5, 1.0],
            cached: true,
            chunks_count: 2,
            model: TtsModelId::Gemini38FlashTts,
            voice: TtsVoiceName::Charon,
        };
        let resp_val = serde_json::to_value(&resp).unwrap();
        assert_eq!(resp_val["durationSec"], 3.42);
        assert_eq!(resp_val["chunksCount"], 2);
        assert_eq!(resp_val["model"], "gemini-3.8-flash-tts");
        assert_eq!(
            serde_json::from_value::<TtsSynthesizeResponse>(resp_val).unwrap(),
            resp
        );

        let quota = TtsQuotaStatus {
            date: "2026-12-14".to_string(),
            requests_today: 4,
            cache_hits_today: 2,
            estimated_limit: 100,
            last_error: None,
            rate_limit_retry_after_sec: Some(30),
        };
        let quota_val = serde_json::to_value(&quota).unwrap();
        assert_eq!(quota_val["requestsToday"], 4);
        assert_eq!(quota_val["rateLimitRetryAfterSec"], 30);
        assert_eq!(
            serde_json::from_value::<TtsQuotaStatus>(quota_val).unwrap(),
            quota
        );
    }
}
