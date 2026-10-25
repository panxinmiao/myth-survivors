use super::*;

fn engine() -> AudioEngine {
    AudioEngine::silent(AudioConfig {
        master_volume: 1.0,
        ..Default::default()
    })
}
fn tone(engine: &mut AudioEngine) -> ClipId {
    let pcm: Vec<_> = (0..4800)
        .map(|i| {
            let v = (i as f32 * 440.0 * std::f32::consts::TAU / 48000.0).sin() * 0.2;
            [v, v]
        })
        .collect();
    engine.load_pcm(&pcm, 48000).unwrap()
}
fn energy(pcm: &[[f32; 2]]) -> f64 {
    pcm.iter()
        .flatten()
        .map(|x| f64::from(*x) * f64::from(*x))
        .sum()
}

#[test]
fn offline_uses_real_mixer_and_releases_one_shots() {
    let mut engine = engine();
    let clip = tone(&mut engine);
    let voice = engine.play(clip, Playback::default()).unwrap();
    let pcm = engine.render_offline_frames(12000).unwrap();
    assert!(energy(&pcm[..4800]) > 10.0);
    assert!(energy(&pcm[6000..]) < 0.00001);
    assert!(!engine.is_playing(voice));
    assert_eq!(engine.stats().active_voices, 0);
    assert_eq!(engine.status().output_frames, 12000);
    assert!(!engine.status().device_active);
}

#[test]
fn pause_freezes_world_but_ui_remains_audible_and_paused_owner_can_stop() {
    let mut engine = engine();
    let clip = tone(&mut engine);
    let world = engine
        .play(
            clip,
            Playback {
                owner: Some(7),
                looped: true,
                ..Default::default()
            },
        )
        .unwrap();
    engine.render_offline_frames(2000).unwrap();
    engine.pause_world(true);
    engine.render_offline_frames(2000).unwrap();
    assert!(energy(&engine.render_offline_frames(2000).unwrap()) < 0.00001);
    let ui = engine
        .play(
            clip,
            Playback {
                bus: Bus::Ui,
                owner: Some(8),
                ..Default::default()
            },
        )
        .unwrap();
    assert!(energy(&engine.render_offline_frames(2000).unwrap()) > 1.0);
    engine.stop_owner(7);
    engine.render_offline_frames(2000).unwrap();
    assert!(!engine.is_playing(world));
    assert!(engine.is_playing(ui));
    engine.pause_world(false);
    engine.render_offline_frames(12000).unwrap();
    assert_eq!(engine.stats().active_voices, 0);
    assert_eq!(engine.stats().stopped, 1);
}

#[test]
fn voices_created_during_pause_wait_and_stop_all_cannot_leak_loops() {
    let mut engine = engine();
    let clip = tone(&mut engine);
    engine.pause_world(true);
    engine
        .play(
            clip,
            Playback {
                looped: true,
                ..Default::default()
            },
        )
        .unwrap();
    assert!(energy(&engine.render_offline_frames(10000).unwrap()) < 0.00001);
    engine.pause_world(false);
    assert!(energy(&engine.render_offline_frames(10000).unwrap()) > 1.0);
    engine.stop_all();
    engine.render_offline_frames(2000).unwrap();
    assert_eq!(engine.stats().active_voices, 0);
    assert!(energy(&engine.render_offline_frames(10000).unwrap()) < 0.00001);
}

#[test]
fn spatial_listener_pans_and_distance_attenuates_real_pcm() {
    let mut engine = engine();
    let clip = tone(&mut engine);
    let voice = engine
        .play(
            clip,
            Playback {
                looped: true,
                position: Some([10.0, 0.0, 0.0]),
                min_distance: 1.0,
                max_distance: 20.0,
                ..Default::default()
            },
        )
        .unwrap();
    let pcm = engine.render_offline_frames(4800).unwrap();
    let left: f32 = pcm.iter().map(|f| f[0] * f[0]).sum();
    let right: f32 = pcm.iter().map(|f| f[1] * f[1]).sum();
    assert!(
        right > left * 1.5,
        "source to listener's right should pan right: {left}/{right}"
    );
    engine.set_position(voice, [30.0, 0.0, 0.0]);
    engine.render_offline_frames(2000).unwrap();
    assert!(energy(&engine.render_offline_frames(4000).unwrap()) < 0.00001);
}

#[test]
fn resource_limits_reject_without_overwriting_live_voices_or_reusing_ids() {
    let mut engine = AudioEngine::silent(AudioConfig {
        max_voices: 1,
        max_clips: 1,
        ..Default::default()
    });
    let clip = tone(&mut engine);
    assert_eq!(
        engine.load_pcm(&[[0.1, 0.1]], 48000),
        Err(AudioError::ClipLimit)
    );
    let old = engine
        .play(
            clip,
            Playback {
                looped: true,
                ..Default::default()
            },
        )
        .unwrap();
    assert_eq!(
        engine.play(clip, Playback::default()),
        Err(AudioError::VoiceLimit)
    );
    assert!(
        !engine.unload_clip(clip),
        "active voices retain their decoded resource budget"
    );
    engine.stop_voice(old);
    engine.render_offline_frames(2000).unwrap();
    let new = engine.play(clip, Playback::default()).unwrap();
    assert_ne!(new, old);
    assert_eq!(engine.stats().rejected, 1);
    engine.stop_all();
    engine.render_offline_frames(2000).unwrap();
    assert!(engine.unload_clip(clip));
    assert_eq!(engine.stats().decoded_bytes, 0);
}

#[test]
fn legacy_stereo_wav_with_mono_block_align_keeps_actual_frame_count() {
    // Original client archives contain PCM stereo WAV headers with nBlockAlign
    // erroneously set to 2. The selected Symphonia 0.6 decoder must derive the
    // frame width from channels/bits and not double the duration or lose an ear.
    let mut bytes = Vec::new();
    bytes.extend_from_slice(b"RIFF");
    bytes.extend_from_slice(&436_u32.to_le_bytes());
    bytes.extend_from_slice(b"WAVEfmt ");
    bytes.extend_from_slice(&16_u32.to_le_bytes());
    bytes.extend_from_slice(&1_u16.to_le_bytes());
    bytes.extend_from_slice(&2_u16.to_le_bytes());
    bytes.extend_from_slice(&48000_u32.to_le_bytes());
    bytes.extend_from_slice(&192000_u32.to_le_bytes());
    bytes.extend_from_slice(&2_u16.to_le_bytes());
    bytes.extend_from_slice(&16_u16.to_le_bytes());
    bytes.extend_from_slice(b"data");
    bytes.extend_from_slice(&400_u32.to_le_bytes());
    for _ in 0..100 {
        bytes.extend_from_slice(&8192_i16.to_le_bytes());
        bytes.extend_from_slice(&(-8192_i16).to_le_bytes());
    }
    let mut engine = engine();
    let clip = engine.load_clip(&bytes).unwrap();
    assert!((engine.clip_duration(clip).unwrap() - 100.0 / 48000.0).abs() < 0.000001);
    engine.play(clip, Playback::default()).unwrap();
    let pcm = engine.render_offline_frames(1000).unwrap();
    assert!(pcm.iter().any(|f| f[0] > 0.1 && f[1] < -0.1));
    assert!(energy(&pcm[200..]) < 0.00001);
}
