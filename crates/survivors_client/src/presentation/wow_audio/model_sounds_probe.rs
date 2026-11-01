//! Bounded Native PCM acceptance of a real placed-model clock and source kits.
use super::*;
use anyhow::{ensure, Context};
use menilla_assets::source_creature_animation::AnimRng;
use menilla_world::{
    runtime::source_doodads::{Doodads, Gate},
    sound::SourceSoundEvent,
};
use myth::prelude::{Affine3A, Scene};

pub(super) fn verify(
    data: &Path,
    manifest: &Value,
    ground: Option<Arc<menilla_world::sound::footsteps::FootstepData>>,
    output: &Path,
) -> Result<Value> {
    const MODEL: &str = r"World\Generic\Human\Passive Doodads\Bellows\bellows.m2";
    const KEY: &str = "native-pcm-bellows";
    const DT: f32 = 1. / 60.;
    const PCM_FRAMES: usize = 800; // 48 kHz / the host's 60 Hz presentation step.

    let chain = Chain::open(data)?;
    let bytes = chain.read(MODEL)?;
    let source = bf::doodad_animation::DoodadAnimation::read(&bytes)?;
    let idle = source
        .idle_clip()
        .context("bellows idle sequence missing")?;
    let authored = idle
        .events
        .iter()
        .filter(|event| bf::doodad_animation::sound_event(event.ident))
        .map(|event| {
            json!({"ident":String::from_utf8_lossy(&event.ident),
        "kit":event.data,"time":event.time,"bone":event.bone,
        "position":event.position})
        })
        .collect::<Vec<_>>();
    let expected = idle
        .events
        .iter()
        .filter(|event| event.ident == *b"$DSL")
        .map(|event| event.data)
        .collect::<HashSet<_>>();
    ensure!(
        idle.looping && expected.len() == 2,
        "bellows must carry two authored looping DSL kits"
    );
    let live_steps = ((idle.duration + 0.2) / DT).ceil() as usize;
    let duration = idle.duration;

    // No GPU/prefab is needed: the actual placed-model host still samples its
    // source rig, action clock, marker crossings and event-point palette.
    let mut scene = Scene::new();
    let mut host = Doodads::default();
    ensure!(
        host.attach(
            &mut scene,
            None,
            KEY,
            &json!({"source_doodad_animation":source}),
            Affine3A::IDENTITY
        )?,
        "real bellows did not arm a source host"
    );
    let mut rng = AnimRng::default();
    let mut audio = WowAudio::new(data, manifest, false, ground)?;
    let sound_files = expected
        .iter()
        .filter_map(|id| audio.kits.get(*id))
        .flat_map(|kit| kit.files.iter().map(|(path, _)| path.to_ascii_lowercase()))
        .collect::<HashSet<_>>();
    audio.music.set_automatic_enabled(&mut audio.engine, false);
    audio.engine.stop_all();
    audio.engine.render_offline_frames(2400)?;

    let mut pcm = Vec::new();
    let mut crossings = Vec::new();
    let mut observed = HashSet::new();
    let mut owners = Vec::<String>::new();
    let mut first_peak = 0f32;
    let mut second_peak = 0f32;
    for frame in 0..live_steps {
        let now = frame as f64 / 60.;
        host.update(
            &mut scene,
            now,
            DT,
            Affine3A::IDENTITY,
            &mut rng,
            &[Gate {
                key: KEY,
                drawn: true,
            }],
        )?;
        let events = host
            .drain_sounds()
            .into_iter()
            .map(|event| {
                let owner = format!("placed:{KEY}:{}", event.owner);
                if !owners.contains(&owner) {
                    owners.push(owner.clone());
                }
                observed.insert(event.kit);
                crossings.push(json!({"host_time":now,"owner":owner,
                "ident":String::from_utf8_lossy(&event.ident),"kit":event.kit,
                "position":event.position}));
                SourceSoundEvent {
                    owner,
                    ident: event.ident,
                    kit: event.kit,
                    position: event.position,
                }
            })
            .collect();
        audio.model_dt = DT;
        audio.source_model_events(events, &owners);
        let block = audio.engine.render_offline_frames(PCM_FRAMES)?;
        if now < 1.1 {
            first_peak = first_peak.max(peak(&block));
        } else {
            second_peak = second_peak.max(peak(&block));
        }
        pcm.extend(block);
    }
    let before_release = audio.model_sounds.stats();
    host.remove(KEY);
    // The same runtime receives an empty live set after actual host removal;
    // its original detached three-second fade is pumped on presentation time.
    for _ in 0..192 {
        // 3.2 s includes a mixer-block tail after the source fade.
        audio.model_dt = DT;
        audio.source_model_events(Vec::new(), &[]);
        pcm.extend(audio.engine.render_offline_frames(PCM_FRAMES)?);
    }
    audio.engine.update(0.);
    let after_release = audio.model_sounds.stats();
    let mixer = audio.model_emitters.stats();
    let tail_peak = peak(&pcm[pcm.len().saturating_sub(4800)..]);
    let released = after_release["registered_owners"] == 0
        && after_release["tracked_model_owners"] == 0
        && after_release["fading"] == 0
        && mixer["live_emitters"] == 0;
    let alternating =
        observed == expected && mixer["loop_voices_started"].as_u64().unwrap_or(0) >= 2;
    let relevant_failures = audio
        .failures
        .iter()
        .filter(|(key, _)| {
            key.as_str() == "source_model_events"
                || sound_files.contains(&key.replace('/', "\\").to_ascii_lowercase())
        })
        .collect::<BTreeMap<_, _>>();
    let passed = alternating
        && first_peak > 1e-5
        && second_peak > 1e-5
        && tail_peak < 1e-6
        && released
        && relevant_failures.is_empty();
    std::fs::create_dir_all(output)?;
    write_wav(&output.join("model-bellows-source.wav"), &pcm)?;
    let report = json!({"passed":passed,"source_model":MODEL,
        "scope":"actual MPQ M2 -> placed Doodads source Clock/pose -> marker crossings -> ModelSoundRuntime -> Game Output -> offline Kira PCM; no GPU, device or game sync",
        "duration":duration,"authored_events":authored,"crossings":crossings,
        "alternating_kits":alternating,"first_kit_window_peak":first_peak,
        "second_kit_window_peak":second_peak,"after_fade_tail_peak":tail_peak,
        "despawn_released":released,"before_release":before_release,
        "after_release":after_release,"output":mixer,"failures":relevant_failures,
        "all_reported_failures":audio.failures,
        "pcm_frames":pcm.len()/2,"sample_rate":48000,"device_active":audio.engine.status().device_active});
    std::fs::write(
        output.join("model-bellows-source.json"),
        serde_json::to_vec_pretty(&report)?,
    )?;
    Ok(report)
}
