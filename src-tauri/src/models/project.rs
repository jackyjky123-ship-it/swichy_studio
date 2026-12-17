use serde::{Deserialize, Serialize};
use std::collections::BTreeMap;

fn default_one() -> f64 {
    1.0
}

fn default_version() -> String {
    "1.0.0".to_string()
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum TrackKind {
    MotionGfx,
    BCut,
    ACut,
    Voice,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum ToolMode {
    Select,
    Split,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub enum EasingType {
    #[default]
    Linear,
    EaseIn,
    EaseOut,
    EaseInOut,
    Spring,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(untagged)]
pub enum PropValue {
    Bool(bool),
    Number(f64),
    String(String),
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum PropFieldType {
    Text,
    Color,
    Number,
    Boolean,
    Select,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Keyframe {
    pub id: String,
    pub time: f64,
    pub value: f64,
    #[serde(default)]
    pub easing: EasingType,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ClipTransform {
    #[serde(default)]
    pub x: f64,
    #[serde(default)]
    pub y: f64,
    #[serde(default = "default_one")]
    pub scale: f64,
    #[serde(default)]
    pub rotation: f64,
    #[serde(default = "default_one")]
    pub opacity: f64,
}

impl Default for ClipTransform {
    fn default() -> Self {
        Self {
            x: 0.0,
            y: 0.0,
            scale: 1.0,
            rotation: 0.0,
            opacity: 1.0,
        }
    }
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct PropSchemaField {
    pub key: String,
    pub label: String,
    #[serde(rename = "type")]
    pub field_type: PropFieldType,
    pub default_value: PropValue,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub min: Option<f64>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub max: Option<f64>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub step: Option<f64>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub options: Option<Vec<String>>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub keyframable: Option<bool>,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct TemplateMeta {
    pub id: String,
    pub name: String,
    pub description: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub category: Option<String>,
    pub default_duration: f64,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub module_path: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub source: Option<String>,
    #[serde(default)]
    pub prop_schema: Vec<PropSchemaField>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub tags: Option<Vec<String>>,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Clip {
    pub id: String,
    pub track_id: String,
    pub kind: TrackKind,
    pub name: String,
    pub timeline_start: f64,
    pub duration: f64,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub source_path: Option<String>,
    #[serde(default)]
    pub source_in: f64,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub source_duration: Option<f64>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub motion_module: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub props: Option<BTreeMap<String, PropValue>>,
    #[serde(default)]
    pub transform: ClipTransform,
    #[serde(default = "default_one")]
    pub volume: f64,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub muted: Option<bool>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub fade_in: Option<f64>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub fade_out: Option<f64>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub waveform_peaks: Option<Vec<f32>>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub keyframes: Option<BTreeMap<String, Vec<Keyframe>>>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub color: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub notes: Option<String>,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Track {
    pub id: String,
    pub kind: TrackKind,
    pub name: String,
    #[serde(default)]
    pub muted: bool,
    #[serde(default)]
    pub hidden: bool,
    #[serde(default)]
    pub locked: bool,
    #[serde(default)]
    pub order: i32,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ProjectManifest {
    #[serde(default = "default_version")]
    pub version: String,
    pub id: String,
    pub name: String,
    pub root_dir: String,
    pub width: u32,
    pub height: u32,
    pub fps: f64,
    #[serde(default)]
    pub tracks: Vec<Track>,
    #[serde(default)]
    pub clips: Vec<Clip>,
    #[serde(default)]
    pub templates: Vec<TemplateMeta>,
    #[serde(default)]
    pub created_at: String,
    #[serde(default)]
    pub updated_at: String,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct MotionFileEntry {
    pub relative_path: String,
    pub content: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub updated_at: Option<String>,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct MediaMetadata {
    pub asset_path: String,
    pub relative_path: String,
    pub file_name: String,
    pub kind: TrackKind,
    pub duration: f64,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub width: Option<u32>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub height: Option<u32>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub fps: Option<f64>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub video_codec: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub audio_codec: Option<String>,
    pub has_audio: bool,
    pub has_video: bool,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub waveform_peaks: Option<Vec<f32>>,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ReferenceVideoInfo {
    pub id: String,
    pub source_path: String,
    pub file_name: String,
    pub duration: f64,
    pub width: u32,
    pub height: u32,
    pub fps: f64,
    pub frame_paths: Vec<String>,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ExportRequest {
    pub project_root: String,
    pub manifest: ProjectManifest,
    pub output_path: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub overlay_dir: Option<String>,
    pub include_motion_overlays: bool,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub crf: Option<u8>,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum ExportStatus {
    Preparing,
    Encoding,
    Completed,
    Failed,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ExportProgress {
    pub percent: f64,
    pub current_time_sec: f64,
    pub total_duration_sec: f64,
    pub status: ExportStatus,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub message: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub output_path: Option<String>,
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn track_kind_and_easing_serialize_to_locked_wire_values() {
        assert_eq!(
            serde_json::to_string(&TrackKind::MotionGfx).unwrap(),
            "\"motion_gfx\""
        );
        assert_eq!(
            serde_json::to_string(&TrackKind::BCut).unwrap(),
            "\"b_cut\""
        );
        assert_eq!(
            serde_json::to_string(&TrackKind::ACut).unwrap(),
            "\"a_cut\""
        );
        assert_eq!(
            serde_json::to_string(&TrackKind::Voice).unwrap(),
            "\"voice\""
        );

        assert_eq!(
            serde_json::to_string(&EasingType::Linear).unwrap(),
            "\"linear\""
        );
        assert_eq!(
            serde_json::to_string(&EasingType::EaseIn).unwrap(),
            "\"easeIn\""
        );
        assert_eq!(
            serde_json::to_string(&EasingType::EaseOut).unwrap(),
            "\"easeOut\""
        );
        assert_eq!(
            serde_json::to_string(&EasingType::EaseInOut).unwrap(),
            "\"easeInOut\""
        );
        assert_eq!(
            serde_json::to_string(&EasingType::Spring).unwrap(),
            "\"spring\""
        );
    }

    #[test]
    fn prop_value_untagged_round_trip() {
        let s: PropValue = serde_json::from_str("\"CutCode\"").unwrap();
        let n: PropValue = serde_json::from_str("42.5").unwrap();
        let b: PropValue = serde_json::from_str("true").unwrap();

        assert_eq!(s, PropValue::String("CutCode".to_string()));
        assert_eq!(n, PropValue::Number(42.5));
        assert_eq!(b, PropValue::Bool(true));

        assert_eq!(serde_json::to_string(&s).unwrap(), "\"CutCode\"");
        assert_eq!(serde_json::to_string(&n).unwrap(), "42.5");
        assert_eq!(serde_json::to_string(&b).unwrap(), "true");
    }

    #[test]
    fn project_manifest_camelcase_round_trip() {
        let mut props = BTreeMap::new();
        props.insert("title".to_string(), PropValue::String("Hello".to_string()));
        props.insert("accentWidth".to_string(), PropValue::Number(8.0));
        props.insert("showBadge".to_string(), PropValue::Bool(true));

        let mut keyframes = BTreeMap::new();
        keyframes.insert(
            "opacity".to_string(),
            vec![
                Keyframe {
                    id: "kf-1".to_string(),
                    time: 0.0,
                    value: 0.0,
                    easing: EasingType::EaseOut,
                },
                Keyframe {
                    id: "kf-2".to_string(),
                    time: 0.4,
                    value: 1.0,
                    easing: EasingType::EaseInOut,
                },
            ],
        );

        let manifest = ProjectManifest {
            version: "1.0.0".to_string(),
            id: "proj-1".to_string(),
            name: "Demo Video".to_string(),
            root_dir: "/tmp/demo".to_string(),
            width: 1920,
            height: 1080,
            fps: 30.0,
            tracks: vec![
                Track {
                    id: "t-motion".to_string(),
                    kind: TrackKind::MotionGfx,
                    name: "Motion GFX".to_string(),
                    muted: false,
                    hidden: false,
                    locked: false,
                    order: 0,
                },
                Track {
                    id: "t-voice".to_string(),
                    kind: TrackKind::Voice,
                    name: "Voice".to_string(),
                    muted: false,
                    hidden: false,
                    locked: false,
                    order: 3,
                },
            ],
            clips: vec![Clip {
                id: "clip-1".to_string(),
                track_id: "t-motion".to_string(),
                kind: TrackKind::MotionGfx,
                name: "Lower Third".to_string(),
                timeline_start: 1.25,
                duration: 4.0,
                source_path: None,
                source_in: 0.0,
                source_duration: None,
                motion_module: Some("motion/kinetic-lower-third.ts".to_string()),
                props: Some(props),
                transform: ClipTransform::default(),
                volume: 1.0,
                muted: Some(false),
                fade_in: None,
                fade_out: None,
                waveform_peaks: None,
                keyframes: Some(keyframes),
                color: Some("#38BDF8".to_string()),
                notes: None,
            }],
            templates: vec![TemplateMeta {
                id: "kinetic-lower-third".to_string(),
                name: "Kinetic Lower Third".to_string(),
                description: "Animated bar and title".to_string(),
                category: Some("Lower Thirds".to_string()),
                default_duration: 4.0,
                module_path: Some("motion/kinetic-lower-third.ts".to_string()),
                source: None,
                prop_schema: vec![PropSchemaField {
                    key: "title".to_string(),
                    label: "Title".to_string(),
                    field_type: PropFieldType::Text,
                    default_value: PropValue::String("Speaker Name".to_string()),
                    min: None,
                    max: None,
                    step: None,
                    options: None,
                    keyframable: Some(false),
                }],
                tags: Some(vec!["lower-third".to_string()]),
            }],
            created_at: "2026-12-14T00:00:00Z".to_string(),
            updated_at: "2026-12-14T00:00:00Z".to_string(),
        };

        let json_val = serde_json::to_value(&manifest).unwrap();
        assert_eq!(json_val["rootDir"], "/tmp/demo");
        assert_eq!(json_val["clips"][0]["timelineStart"], 1.25);
        assert_eq!(json_val["clips"][0]["kind"], "motion_gfx");
        assert_eq!(
            json_val["clips"][0]["keyframes"]["opacity"][0]["easing"],
            "easeOut"
        );
        assert_eq!(json_val["templates"][0]["propSchema"][0]["type"], "text");
        assert_eq!(
            json_val["templates"][0]["propSchema"][0]["defaultValue"],
            "Speaker Name"
        );

        let serialized = serde_json::to_string(&manifest).unwrap();
        let deserialized: ProjectManifest = serde_json::from_str(&serialized).unwrap();
        assert_eq!(manifest, deserialized);
    }

    #[test]
    fn media_reference_and_export_contracts_round_trip() {
        let media = MediaMetadata {
            asset_path: "/tmp/proj/assets/voice/narration.wav".to_string(),
            relative_path: "assets/voice/narration.wav".to_string(),
            file_name: "narration.wav".to_string(),
            kind: TrackKind::Voice,
            duration: 12.5,
            width: None,
            height: None,
            fps: None,
            video_codec: None,
            audio_codec: Some("pcm_s16le".to_string()),
            has_audio: true,
            has_video: false,
            waveform_peaks: Some(vec![0.1, 0.85, 0.4]),
        };
        let media_val = serde_json::to_value(&media).unwrap();
        assert_eq!(media_val["relativePath"], "assets/voice/narration.wav");
        assert_eq!(media_val["hasAudio"], true);
        assert_eq!(
            serde_json::from_value::<MediaMetadata>(media_val).unwrap(),
            media
        );

        let ref_vid = ReferenceVideoInfo {
            id: "ref-1".to_string(),
            source_path: "/tmp/ref.mp4".to_string(),
            file_name: "ref.mp4".to_string(),
            duration: 6.0,
            width: 1920,
            height: 1080,
            fps: 60.0,
            frame_paths: vec![".ai-editor/reference_frames/ref_1_01.jpg".to_string()],
        };
        let ref_val = serde_json::to_value(&ref_vid).unwrap();
        assert_eq!(
            ref_val["framePaths"][0],
            ".ai-editor/reference_frames/ref_1_01.jpg"
        );
        assert_eq!(
            serde_json::from_value::<ReferenceVideoInfo>(ref_val).unwrap(),
            ref_vid
        );

        let progress = ExportProgress {
            percent: 45.5,
            current_time_sec: 4.55,
            total_duration_sec: 10.0,
            status: ExportStatus::Encoding,
            message: Some("Encoding frame 137".to_string()),
            output_path: None,
        };
        let prog_val = serde_json::to_value(&progress).unwrap();
        assert_eq!(prog_val["status"], "encoding");
        assert_eq!(prog_val["currentTimeSec"], 4.55);
        assert_eq!(
            serde_json::from_value::<ExportProgress>(prog_val).unwrap(),
            progress
        );
    }
}
