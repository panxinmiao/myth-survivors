//! Game asset-source policy for the shared Menilla music controller.
use anyhow::Result;
use benilla_formats::Chain;
use menilla_world::sound::stream_source::StreamSource;
use std::{path::Path, sync::Arc};

#[cfg(target_arch = "wasm32")]
pub(super) use menilla_world::sound::music::fetch_browser_audio;
pub(super) use menilla_world::sound::music::MusicController;

struct GameStreamSource(crate::assets::content::SupplementalSource);
impl StreamSource for GameStreamSource {
    fn read(&self, chain: &Chain, name: &str) -> Result<Vec<u8>> {
        self.0.read(chain, name)
    }
    fn contains(&self, chain: &Chain, name: &str) -> bool {
        self.0.contains(chain, name)
    }
}

pub(super) fn new_with_source(
    data: &Path,
    supplemental: crate::assets::content::SupplementalSource,
) -> Result<MusicController> {
    MusicController::new_with_source(data, Arc::new(GameStreamSource(supplemental)))
}

#[cfg(all(test, not(target_arch = "wasm32")))]
mod tests {
    use super::*;
    use menilla_world::sound::music::{OpenResult, GLUE_THEME};
    use myth_audio::{AudioEngine, Bus, Playback, PreparedStream};
    use serde_json::json;
    use std::{sync::mpsc, time::Duration};
    /// Real archive/decode acceptance including the host's run-ID cleanup. No
    /// audio device, profile writes, gameplay mutation by audio, or UI injection.
    #[test]
    #[ignore = "requires original local MPQ assets; set MYTH_WOW_DATA"]
    fn installed_login_theme_and_enter_world_follow_real_menu_lifecycle() {
        use super::super::WowAudio;
        use survivors_core::{Command, Simulation};

        fn sync(audio: &mut WowAudio, sim: &Simulation) {
            let hash = sim.state_hash();
            audio.sync(
                &sim.snapshot(),
                &[],
                0.01,
                [0.; 3],
                [0., 0., 0., 1.],
                &crate::presentation::wow_audio::ProbeSpace::default(),
                720,
            );
            assert_eq!(sim.state_hash(), hash, "audio must not mutate the core");
        }
        fn render(engine: &mut AudioEngine, frames: usize) -> Vec<[f32; 2]> {
            let mut pcm = Vec::with_capacity(frames);
            while pcm.len() < frames {
                // Let Kira's streaming decoder keep up with the offline sink.
                std::thread::sleep(Duration::from_millis(2));
                pcm.extend(
                    engine
                        .render_offline_frames((frames - pcm.len()).min(256))
                        .unwrap(),
                );
            }
            pcm
        }
        fn wait_theme(audio: &mut WowAudio, sim: &Simulation) {
            let deadline = std::time::Instant::now() + Duration::from_secs(10);
            while audio.music.audit().glue.is_none() && std::time::Instant::now() < deadline {
                sync(audio, sim);
                render(&mut audio.engine, 256);
            }
            assert!(
                audio.music.audit().glue.is_some(),
                "{}",
                audio.music.evidence()
            );
        }

        let data = std::env::var_os("MYTH_WOW_DATA").expect("set MYTH_WOW_DATA");
        let root = Path::new(env!("CARGO_MANIFEST_DIR")).join("../..");
        let source = crate::assets::content::WowSource::open(Path::new(&data)).unwrap();
        let mage = source.actor("mage").unwrap();
        let mut manifest = serde_json::json!({
            "models":{"mage":mage.metadata},
            "region":crate::assets::content::native_region::region_source_metadata(512.).unwrap(),
        });
        manifest["region"]["loaded"] = json!(false);
        let output = root.join("artifacts/login-audio");
        std::fs::create_dir_all(&output).unwrap();
        let mut audio = WowAudio::new(Path::new(&data), &manifest, false, None).unwrap();
        let glue_lua = String::from_utf8(
            audio
                .chain
                .read(r"Interface\GlueXML\GlueParent.lua")
                .unwrap(),
        )
        .unwrap();
        let select_lua = String::from_utf8(
            audio
                .chain
                .read(r"Interface\GlueXML\CharacterSelect.lua")
                .unwrap(),
        )
        .unwrap();
        assert!(glue_lua.contains(&GLUE_THEME.replace('\\', "\\\\")));
        assert!(select_lua.contains("PlaySound(\"gsCharacterSelectionEnterWorld\")"));
        let cue = audio
            .kits
            .interface_sound("gsCharacterSelectionEnterWorld")
            .unwrap();
        let cue_id = cue.id;
        let cue_path = cue.files[0].0.clone();
        let cue_volume = cue.volume;
        assert_eq!(cue_id, 809);
        assert_eq!(cue_volume, 0.4);

        // Capture the actual original enter-world clip separately from music.
        let mut cue_engine = AudioEngine::silent(myth_audio::AudioConfig {
            master_volume: 1.,
            ..Default::default()
        });
        let clip = cue_engine
            .load_clip(&audio.chain.read(&cue_path).unwrap())
            .unwrap();
        cue_engine
            .play(
                clip,
                Playback {
                    bus: Bus::Ui,
                    volume: cue_volume,
                    ..Default::default()
                },
            )
            .unwrap();
        let cue_pcm = render(&mut cue_engine, 48_000);
        let cue_peak = super::super::peak(&cue_pcm);
        assert!(cue_peak > 0.001);
        super::super::write_wav(&output.join("enter-world.wav"), &cue_pcm).unwrap();

        let mut settings = crate::settings::AudioSettings {
            master: 1.,
            music: 1.,
            ui: 0.,
            sfx: 0.,
            ambience: 0.,
        };
        audio.apply_settings(&settings);
        let mut sim = Simulation::new(6026);
        assert_eq!(sim.snapshot().phase, survivors_core::Phase::Menu);
        assert_eq!(audio.phase, survivors_core::Phase::Menu);
        wait_theme(&mut audio, &sim);
        let voice = audio.music.audit().glue.unwrap();
        audio.engine.pause_world(true);
        let theme_pcm = render(&mut audio.engine, 144_000);
        let theme_peak = super::super::peak(&theme_pcm);
        assert!(theme_peak > 0.001, "login stream opened without music PCM");
        super::super::write_wav(&output.join("login-theme.wav"), &theme_pcm).unwrap();
        for _ in 0..40 {
            sync(&mut audio, &sim);
        }
        assert_eq!(
            audio.music.audit().glue,
            Some(voice),
            "same menu must not restart theme"
        );
        assert_eq!(audio.music.audit().played[GLUE_THEME], 1);

        settings.music = 0.;
        audio.apply_settings(&settings);
        render(&mut audio.engine, 4800);
        let muted = render(&mut audio.engine, 4800);
        assert!(super::super::peak(&muted) < 0.00001);
        settings.music = 1.;
        audio.apply_settings(&settings);
        render(&mut audio.engine, 4800);
        assert_eq!(
            audio.music.audit().glue,
            Some(voice),
            "volume changes must not restart music"
        );
        assert_eq!(audio.music.audit().played[GLUE_THEME], 1);

        let before_cue = audio.plays.get(&cue_id.to_string()).copied().unwrap_or(0);
        let menu_hash = sim.state_hash();
        audio.begin_world_entry();
        assert_eq!(sim.state_hash(), menu_hash);
        assert_eq!(sim.snapshot().phase, survivors_core::Phase::Menu);
        assert!(audio.music.audit().glue.is_none());
        assert_eq!(audio.plays[&cue_id.to_string()] - before_cue, 1);
        for _ in 0..3 {
            audio.begin_world_entry();
            sync(&mut audio, &sim);
        }
        assert!(audio.music.audit().glue.is_none());
        assert_eq!(audio.music.evidence()["automatic_enabled"], false);
        assert_eq!(audio.plays[&cue_id.to_string()] - before_cue, 1);
        audio.cancel_world_entry();
        wait_theme(&mut audio, &sim);
        assert_eq!(sim.state_hash(), menu_hash);
        assert!(audio.music.audit().glue.is_some());
        assert_eq!(audio.music.evidence()["automatic_enabled"], true);
        assert!(!audio.world_entry_pending);
        let glue_plays_after_cancel = audio.music.audit().played[GLUE_THEME];
        assert_eq!(glue_plays_after_cancel, 2);
        // Finish the cancelled request's old source fade before checking the
        // next request's single remaining stream.
        render(&mut audio.engine, 148_800);
        audio.begin_world_entry();
        let entry_voice = audio.world_entry_voice.expect("entry cue was admitted");
        let cue_at_click = audio.plays[&cue_id.to_string()];
        assert_eq!(cue_at_click - before_cue, 2);
        let menu_run = sim.snapshot().run_id;
        sim.command(Command::Start).unwrap();
        audio.accepted_command(&Command::Start);
        assert_ne!(sim.snapshot().run_id, menu_run);
        sync(&mut audio, &sim);
        assert!(audio.music.audit().glue.is_none());
        assert!(
            audio.engine.is_playing(entry_voice),
            "cached commit cut off the entry cue"
        );
        assert_eq!(audio.plays[&cue_id.to_string()], cue_at_click);
        sync(&mut audio, &sim);
        assert_eq!(audio.plays[&cue_id.to_string()], cue_at_click);
        // Isolate the already-armed glue fade from a possible area music open.
        // This does not stop the fading glue voice (its handle was released).
        audio.music.set_automatic_enabled(&mut audio.engine, false);
        let fade_pcm = render(&mut audio.engine, 4800);
        assert_eq!(
            audio.engine.stats().active_streams,
            1,
            "run reset must preserve the 3-second glue fade"
        );
        assert!(
            super::super::peak(&fade_pcm) > 0.001,
            "theme was hard-cut on Start"
        );
        render(&mut audio.engine, 148_800);
        assert_eq!(audio.engine.stats().active_streams, 0);

        audio.music.set_automatic_enabled(&mut audio.engine, true);
        sim.command(Command::ReturnToMenu).unwrap();
        wait_theme(&mut audio, &sim);
        assert_eq!(
            audio.music.audit().played[GLUE_THEME],
            glue_plays_after_cancel + 1
        );
        sim.command(Command::Start).unwrap();
        audio.accepted_command(&Command::Start);
        sync(&mut audio, &sim);
        // Control worker delivery so this is a deterministic late-open test,
        // independent of MPQ cache/disk speed and worker scheduling.
        let (request_send, request_receive) = mpsc::sync_channel(1);
        let (result_send, result_receive) = mpsc::sync_channel(1);
        audio
            .music
            .replace_open_worker_for_test(request_send, result_receive);
        sim.command(Command::ReturnToMenu).unwrap();
        sync(&mut audio, &sim); // queued archive request
        let delayed = request_receive.try_recv().unwrap();
        sim.command(Command::Start).unwrap();
        audio.accepted_command(&Command::Start);
        sync(&mut audio, &sim); // invalidate before the result can land
        result_send
            .send(OpenResult {
                serial: delayed.serial,
                stream: Ok(PreparedStream::from_bytes(Arc::from(
                    audio.chain.read(GLUE_THEME).unwrap(),
                ))
                .unwrap()),
            })
            .unwrap();
        for _ in 0..50 {
            render(&mut audio.engine, 256);
            sync(&mut audio, &sim);
        }
        assert!(audio.music.audit().glue.is_none());
        assert!(!audio.music.audit().glue_requested);
        assert_eq!(
            audio.music.audit().played[GLUE_THEME],
            glue_plays_after_cancel + 1,
            "stale menu open landed in world"
        );
        audio.engine.stop_all();
        render(&mut audio.engine, 4800);
        assert_eq!(audio.engine.stats().active_streams, 0);
        // A transient capacity failure must recover in the SAME menu, without
        // requiring the user to start a run or change audio settings.
        let mut retry_music = MusicController::new(Path::new(&data)).unwrap();
        let mut limited = AudioEngine::silent(myth_audio::AudioConfig {
            max_voices: 1,
            ..Default::default()
        });
        let blocker_clip = limited.load_pcm(&[[0.01; 2]; 4800], 48_000).unwrap();
        let blocker = limited
            .play(
                blocker_clip,
                Playback {
                    bus: Bus::Ui,
                    looped: true,
                    ..Default::default()
                },
            )
            .unwrap();
        let deadline = std::time::Instant::now() + Duration::from_secs(10);
        while retry_music.audit().glue_retry_at == 0. && std::time::Instant::now() < deadline {
            retry_music.update(&mut limited, 0, None, None, 720, false, 0.01);
            render(&mut limited, 256);
        }
        assert!(retry_music.audit().glue_retry_at > retry_music.audit().now);
        assert!(retry_music.audit().glue.is_none());
        assert!(!retry_music.audit().glue_requested);
        limited.stop_voice(blocker);
        render(&mut limited, 4800);
        while retry_music.audit().glue.is_none() && std::time::Instant::now() < deadline {
            retry_music.update(&mut limited, 0, None, None, 720, false, 0.01);
            render(&mut limited, 256);
        }
        assert!(
            retry_music.audit().glue.is_some(),
            "same-menu retry did not recover"
        );
        assert_eq!(retry_music.audit().played[GLUE_THEME], 1);
        limited.stop_all();
        render(&mut limited, 4800);
        assert_eq!(limited.stats().active_streams, 0);
        let report = json!({"passed":true,"source":"original MPQ GlueXML + pinned benilla sound/glue.rs",
            "theme_peak":theme_peak,"enter_world_peak":cue_peak,"enter_world_kit":cue_id,
            "enter_world_file":cue_path,"enter_world_volume":cue_volume,
            "initial_menu":true,"same_menu_does_not_restart":true,"music_mute_and_resume":true,
            "world_pause_keeps_music":true,"real_start_run_id_handoff":true,"world_entry_cue_once":true,
            "accepted_entry_precedes_core_start":true,"loading_keeps_core_menu":true,
            "pending_entry_does_not_repeat_cue":true,"cached_commit_preserves_cue":true,
            "cancel_restores_login_theme":true,
            "return_to_menu_restarts":true,"stale_menu_request_discarded":true,
            "temporary_stream_capacity_retries_same_menu":true,
            "stop_releases_streams":true,"music":audio.music.evidence(),"human_listening_verified":false});
        std::fs::write(
            output.join("login-audio.json"),
            serde_json::to_vec_pretty(&report).unwrap(),
        )
        .unwrap();
    }
}
