//! Built-in playable studio demo project with multi-track Video + MotionScene + Audio.

use crate::motion_scene::{
    ColorRgba, LayerGradient, LayerKind, LayerStroke, LayerText, MotionLayer, MotionScene,
    ShaderQuadParams,
};
use crate::project::{
    normalize_manifest, BlendMode, Clip, EasingType, Keyframe, Marker, ProjectManifest, StripType,
    TextAlign, Track, TrackKind, Transition, TransitionKind, TransitionPlacement,
};
use std::collections::BTreeMap;

/// Bundle returned by [`create_demo_project`] containing the canonical manifest
/// and its accompanying JSON motion scenes (`relative_path -> MotionScene`).
#[derive(Debug, Clone)]
pub struct DemoProjectBundle {
    pub manifest: ProjectManifest,
    pub motion_scenes: BTreeMap<String, MotionScene>,
}

fn procedural_waveform(buckets: usize, seed: f32) -> Vec<f32> {
    (0..buckets)
        .map(|i| {
            let t = i as f32 / buckets.max(1) as f32;
            let env = (t * std::f32::consts::PI).sin().powf(0.45);
            let phrase = ((t * 17.0 + seed).sin().abs() * 0.65
                + (t * 43.0 + seed * 2.1).cos().abs() * 0.35)
                .clamp(0.08, 1.0);
            (env * phrase * 0.92).clamp(0.04, 1.0)
        })
        .collect()
}

fn build_hook_scene() -> MotionScene {
    let mut title_kf = BTreeMap::new();
    title_kf.insert(
        "y".to_string(),
        vec![
            Keyframe {
                id: "kf-y-0".into(),
                time: 0.0,
                value: 460.0,
                easing: EasingType::Linear,
            },
            Keyframe {
                id: "kf-y-1".into(),
                time: 0.65,
                value: 390.0,
                easing: EasingType::Spring,
            },
        ],
    );
    title_kf.insert(
        "opacity".to_string(),
        vec![
            Keyframe {
                id: "kf-op-0".into(),
                time: 0.0,
                value: 0.0,
                easing: EasingType::Linear,
            },
            Keyframe {
                id: "kf-op-1".into(),
                time: 0.4,
                value: 1.0,
                easing: EasingType::EaseOut,
            },
        ],
    );

    let mut badge_kf = BTreeMap::new();
    badge_kf.insert(
        "scale".to_string(),
        vec![
            Keyframe {
                id: "kf-sc-0".into(),
                time: 0.0,
                value: 0.82,
                easing: EasingType::Linear,
            },
            Keyframe {
                id: "kf-sc-1".into(),
                time: 0.5,
                value: 1.0,
                easing: EasingType::Spring,
            },
        ],
    );

    MotionScene {
        version: "1.0".to_string(),
        id: Some("scene-1-hook".to_string()),
        name: Some("Scene 1 · Studio Hook".to_string()),
        width: 1920,
        height: 1080,
        fps: 30.0,
        duration: 4.5,
        background: ColorRgba::from_hex("#141720").unwrap(),
        layers: vec![
            MotionLayer {
                id: "bg-gradient".into(),
                name: Some("Backdrop Gradient".into()),
                kind: LayerKind::Gradient,
                start_time: 0.0,
                end_time: None,
                x: 0.0,
                y: 0.0,
                width: 1920.0,
                height: 1080.0,
                anchor_x: 0.5,
                anchor_y: 0.5,
                scale_x: 1.0,
                scale_y: 1.0,
                rotation: 0.0,
                opacity: 1.0,
                corner_radius: 0.0,
                fill: None,
                stroke: None,
                gradient: Some(LayerGradient {
                    start_color: ColorRgba::from_hex("#111b2e").unwrap(),
                    end_color: ColorRgba::from_hex("#19191f").unwrap(),
                    angle_deg: 135.0,
                }),
                text: None,
                image_path: None,
                shader: None,
                blend_mode: BlendMode::Normal,
                keyframes: BTreeMap::new(),
            },
            MotionLayer {
                id: "ambient-glow".into(),
                name: Some("Ambient Cobalt Glow".into()),
                kind: LayerKind::ShaderQuad,
                start_time: 0.0,
                end_time: None,
                x: 360.0,
                y: 120.0,
                width: 1200.0,
                height: 840.0,
                anchor_x: 0.5,
                anchor_y: 0.5,
                scale_x: 1.0,
                scale_y: 1.0,
                rotation: 0.0,
                opacity: 0.72,
                corner_radius: 40.0,
                fill: None,
                stroke: None,
                gradient: None,
                text: None,
                image_path: None,
                shader: Some(ShaderQuadParams {
                    effect: "radial_glow".into(),
                    params: [0.5, 0.45, 0.75, 1.0],
                    color_a: ColorRgba::from_hex("#3584e4").unwrap(),
                    color_b: ColorRgba::from_hex("#2d9a5b").unwrap(),
                }),
                blend_mode: BlendMode::Screen,
                keyframes: BTreeMap::new(),
            },
            MotionLayer {
                id: "hero-card".into(),
                name: Some("Hero Glass Card".into()),
                kind: LayerKind::RoundedRect,
                start_time: 0.1,
                end_time: None,
                x: 240.0,
                y: 280.0,
                width: 1440.0,
                height: 460.0,
                anchor_x: 0.5,
                anchor_y: 0.5,
                scale_x: 1.0,
                scale_y: 1.0,
                rotation: 0.0,
                opacity: 0.92,
                corner_radius: 28.0,
                fill: Some(ColorRgba::from_hex("#1e2330e6").unwrap()),
                stroke: Some(LayerStroke {
                    color: ColorRgba::from_hex("#3584e4cc").unwrap(),
                    width: 2.5,
                }),
                gradient: None,
                text: None,
                image_path: None,
                shader: None,
                blend_mode: BlendMode::Normal,
                keyframes: badge_kf,
            },
            MotionLayer {
                id: "accent-pill".into(),
                name: Some("Native Badge".into()),
                kind: LayerKind::RoundedRect,
                start_time: 0.2,
                end_time: None,
                x: 320.0,
                y: 330.0,
                width: 320.0,
                height: 46.0,
                anchor_x: 0.5,
                anchor_y: 0.5,
                scale_x: 1.0,
                scale_y: 1.0,
                rotation: 0.0,
                opacity: 1.0,
                corner_radius: 23.0,
                fill: Some(ColorRgba::from_hex("#3584e4").unwrap()),
                stroke: None,
                gradient: None,
                text: None,
                image_path: None,
                shader: None,
                blend_mode: BlendMode::Normal,
                keyframes: BTreeMap::new(),
            },
            MotionLayer {
                id: "hero-title".into(),
                name: Some("Main Headline".into()),
                kind: LayerKind::Text,
                start_time: 0.15,
                end_time: None,
                x: 320.0,
                y: 390.0,
                width: 1280.0,
                height: 160.0,
                anchor_x: 0.0,
                anchor_y: 0.0,
                scale_x: 1.0,
                scale_y: 1.0,
                rotation: 0.0,
                opacity: 1.0,
                corner_radius: 0.0,
                fill: None,
                stroke: None,
                gradient: None,
                text: Some(LayerText {
                    content: "ANAKOT NATIVE STUDIO".into(),
                    font_size: 86.0,
                    color: ColorRgba::from_hex("#f2f2f4").unwrap(),
                    font_weight: 800,
                    align: TextAlign::Left,
                    line_height: 1.15,
                }),
                image_path: None,
                shader: None,
                blend_mode: BlendMode::Normal,
                keyframes: title_kf,
            },
            MotionLayer {
                id: "hero-subtitle".into(),
                name: Some("Subtitle".into()),
                kind: LayerKind::Text,
                start_time: 0.45,
                end_time: None,
                x: 320.0,
                y: 550.0,
                width: 1200.0,
                height: 90.0,
                anchor_x: 0.0,
                anchor_y: 0.0,
                scale_x: 1.0,
                scale_y: 1.0,
                rotation: 0.0,
                opacity: 0.9,
                corner_radius: 0.0,
                fill: None,
                stroke: None,
                gradient: None,
                text: Some(LayerText {
                    content: "Pure-Rust wgpu + Slang NLE · Real-Time AI Co-Editor".into(),
                    font_size: 38.0,
                    color: ColorRgba::from_hex("#a8a8b2").unwrap(),
                    font_weight: 500,
                    align: TextAlign::Left,
                    line_height: 1.3,
                }),
                image_path: None,
                shader: None,
                blend_mode: BlendMode::Normal,
                keyframes: BTreeMap::new(),
            },
        ],
    }
}

fn build_lower_third_scene() -> MotionScene {
    let mut slide_kf = BTreeMap::new();
    slide_kf.insert(
        "x".to_string(),
        vec![
            Keyframe {
                id: "lt-x-0".into(),
                time: 0.0,
                value: -520.0,
                easing: EasingType::Linear,
            },
            Keyframe {
                id: "lt-x-1".into(),
                time: 0.55,
                value: 100.0,
                easing: EasingType::EaseOut,
            },
            Keyframe {
                id: "lt-x-2".into(),
                time: 3.45,
                value: 100.0,
                easing: EasingType::Linear,
            },
            Keyframe {
                id: "lt-x-3".into(),
                time: 4.0,
                value: -520.0,
                easing: EasingType::EaseIn,
            },
        ],
    );

    MotionScene {
        version: "1.0".to_string(),
        id: Some("scene-2-lower-third".to_string()),
        name: Some("Scene 2 · Feature Callout".to_string()),
        width: 1920,
        height: 1080,
        fps: 30.0,
        duration: 4.0,
        background: ColorRgba::from_hex("#161922").unwrap(),
        layers: vec![
            MotionLayer {
                id: "lt-bg".into(),
                name: Some("Callout Bar".into()),
                kind: LayerKind::RoundedRect,
                start_time: 0.0,
                end_time: None,
                x: 100.0,
                y: 820.0,
                width: 780.0,
                height: 140.0,
                anchor_x: 0.5,
                anchor_y: 0.5,
                scale_x: 1.0,
                scale_y: 1.0,
                rotation: 0.0,
                opacity: 0.94,
                corner_radius: 16.0,
                fill: Some(ColorRgba::from_hex("#242424f0").unwrap()),
                stroke: Some(LayerStroke {
                    color: ColorRgba::from_hex("#2d9a5b").unwrap(),
                    width: 3.0,
                }),
                gradient: None,
                text: None,
                image_path: None,
                shader: None,
                blend_mode: BlendMode::Normal,
                keyframes: slide_kf,
            },
            MotionLayer {
                id: "lt-title".into(),
                name: Some("Callout Title".into()),
                kind: LayerKind::Text,
                start_time: 0.2,
                end_time: Some(3.8),
                x: 140.0,
                y: 846.0,
                width: 700.0,
                height: 54.0,
                anchor_x: 0.0,
                anchor_y: 0.0,
                scale_x: 1.0,
                scale_y: 1.0,
                rotation: 0.0,
                opacity: 1.0,
                corner_radius: 0.0,
                fill: None,
                stroke: None,
                gradient: None,
                text: Some(LayerText {
                    content: "Live Scene-by-Scene Streaming".into(),
                    font_size: 40.0,
                    color: ColorRgba::from_hex("#f2f2f4").unwrap(),
                    font_weight: 700,
                    align: TextAlign::Left,
                    line_height: 1.2,
                }),
                image_path: None,
                shader: None,
                blend_mode: BlendMode::Normal,
                keyframes: BTreeMap::new(),
            },
            MotionLayer {
                id: "lt-sub".into(),
                name: Some("Callout Subtitle".into()),
                kind: LayerKind::Text,
                start_time: 0.3,
                end_time: Some(3.7),
                x: 140.0,
                y: 904.0,
                width: 700.0,
                height: 40.0,
                anchor_x: 0.0,
                anchor_y: 0.0,
                scale_x: 1.0,
                scale_y: 1.0,
                rotation: 0.0,
                opacity: 0.85,
                corner_radius: 0.0,
                fill: None,
                stroke: None,
                gradient: None,
                text: Some(LayerText {
                    content: "Follow AI · 60fps wgpu Stage · Non-Blocking Chat".into(),
                    font_size: 26.0,
                    color: ColorRgba::from_hex("#6ee79b").unwrap(),
                    font_weight: 500,
                    align: TextAlign::Left,
                    line_height: 1.2,
                }),
                image_path: None,
                shader: None,
                blend_mode: BlendMode::Normal,
                keyframes: BTreeMap::new(),
            },
        ],
    }
}

/// Create the built-in multi-track demo project + accompanying JSON motion scenes
/// so the native studio launches straight into an immediately playable timeline.
pub fn create_demo_project() -> DemoProjectBundle {
    let mut hook_clip = Clip::new(
        "clip-scene-1",
        "track-v2",
        TrackKind::Video,
        "Scene 1 · Studio Hook",
        0.0,
        4.5,
    );
    hook_clip.motion_scene = Some("motion/scene-1-hook.motion.json".into());
    hook_clip.strip_type = Some(StripType::Motion);
    hook_clip.intro_transition = Some(Transition {
        kind: TransitionKind::Fade,
        placement: TransitionPlacement::Intro,
        duration: 0.45,
        easing: EasingType::EaseOut,
        preset: None,
        linked: false,
    });
    hook_clip.outro_transition = Some(Transition {
        kind: TransitionKind::Dissolve,
        placement: TransitionPlacement::Outro,
        duration: 0.5,
        easing: EasingType::EaseInOut,
        preset: None,
        linked: false,
    });

    let mut lower_third_clip = Clip::new(
        "clip-scene-2",
        "track-v2",
        TrackKind::Video,
        "Scene 2 · Feature Callout",
        4.5,
        4.0,
    );
    lower_third_clip.motion_scene = Some("motion/scene-2-lower-third.motion.json".into());
    lower_third_clip.strip_type = Some(StripType::Motion);
    lower_third_clip.intro_transition = Some(Transition {
        kind: TransitionKind::SlideLeft,
        placement: TransitionPlacement::Intro,
        duration: 0.4,
        easing: EasingType::EaseOut,
        preset: None,
        linked: false,
    });

    let mut main_video = Clip::new(
        "clip-v1-a",
        "track-v1",
        TrackKind::Video,
        "Main Footage · A-Roll",
        0.0,
        8.5,
    );
    main_video.strip_type = Some(StripType::Color);
    main_video.color = Some("#1f62b8".into());

    let mut voice_clip = Clip::new(
        "clip-voice-1",
        "track-a1",
        TrackKind::Audio,
        "Narration · Demo VO",
        0.2,
        7.8,
    );
    voice_clip.strip_type = Some(StripType::Sound);
    voice_clip.fade_in = Some(0.15);
    voice_clip.fade_out = Some(0.25);
    voice_clip.waveform_peaks = Some(procedural_waveform(200, 0.7));

    let mut music_clip = Clip::new(
        "clip-music-1",
        "track-a2",
        TrackKind::Audio,
        "Ambient Synth Bed",
        0.0,
        8.5,
    );
    music_clip.strip_type = Some(StripType::Sound);
    music_clip.volume = 0.25;
    music_clip.fade_in = Some(0.4);
    music_clip.fade_out = Some(0.8);
    music_clip.waveform_peaks = Some(procedural_waveform(200, 2.3));

    let mut manifest = ProjectManifest {
        version: "2.0.0".into(),
        id: "proj_demo_native".into(),
        name: "Anakot Native Demo".into(),
        root_dir: "demo-project".into(),
        width: 1920,
        height: 1080,
        fps: 30.0,
        tracks: vec![
            Track {
                id: "track-v2".into(),
                kind: TrackKind::Video,
                name: "V2".into(),
                muted: false,
                hidden: false,
                locked: false,
                order: 0,
                channel: Some(4),
            },
            Track {
                id: "track-v1".into(),
                kind: TrackKind::Video,
                name: "V1".into(),
                muted: false,
                hidden: false,
                locked: false,
                order: 1,
                channel: Some(3),
            },
            Track {
                id: "track-a1".into(),
                kind: TrackKind::Audio,
                name: "A1".into(),
                muted: false,
                hidden: false,
                locked: false,
                order: 2,
                channel: Some(2),
            },
            Track {
                id: "track-a2".into(),
                kind: TrackKind::Audio,
                name: "A2".into(),
                muted: false,
                hidden: false,
                locked: false,
                order: 3,
                channel: Some(1),
            },
        ],
        clips: vec![
            hook_clip,
            lower_third_clip,
            main_video,
            voice_clip,
            music_clip,
        ],
        templates: Vec::new(),
        markers: Some(vec![
            Marker {
                id: "marker-hook".into(),
                name: "Hook Peak".into(),
                time: 1.5,
                color: Some("#3584e4".into()),
            },
            Marker {
                id: "marker-scene-2".into(),
                name: "Scene 2 Beat".into(),
                time: 4.5,
                color: Some("#2d9a5b".into()),
            },
        ]),
        start_frame: Some(0),
        end_frame: Some(255),
        preview_range: None,
        color_management: None,
        default_font_family: None,
        scene: crate::scene::SceneStore::default(),
        created_at: "2026-12-27T00:00:00Z".into(),
        updated_at: "2026-12-27T00:00:00Z".into(),
    };
    normalize_manifest(&mut manifest);

    let mut motion_scenes = BTreeMap::new();
    motion_scenes.insert(
        "motion/scene-1-hook.motion.json".to_string(),
        build_hook_scene(),
    );
    motion_scenes.insert(
        "motion/scene-2-lower-third.motion.json".to_string(),
        build_lower_third_scene(),
    );

    DemoProjectBundle {
        manifest,
        motion_scenes,
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::motion_scene::evaluate_scene;

    #[test]
    fn demo_project_has_tracks_waveforms_and_evaluable_motion_scenes() {
        let bundle = create_demo_project();
        assert_eq!(bundle.manifest.tracks.len(), 4);
        assert_eq!(bundle.manifest.clips.len(), 5);
        assert_eq!(bundle.motion_scenes.len(), 2);
        assert!((bundle.manifest.duration_sec() - 8.5).abs() < 1e-6);

        for scene in bundle.motion_scenes.values() {
            let frame = evaluate_scene(scene, 1.0);
            assert_eq!(frame.width, 1920);
            assert_eq!(frame.height, 1080);
            assert!(!frame.primitives.is_empty());
        }
    }
}
