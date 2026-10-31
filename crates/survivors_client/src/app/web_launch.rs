use super::*;

pub(crate) fn run_browser(data_url: &str) -> Result<(), Box<dyn std::error::Error>> {
    let window = web_sys::window().ok_or("Browser window unavailable")?;
    let mut options = Options {
        launch_started: Some(Instant::now()),
        seed: 42,
        data: PathBuf::from(data_url),
        camera_yaw: camera::DEFAULT_YAW_DEGREES,
        camera_pitch: camera::DEFAULT_PITCH_DEGREES,
        camera_distance: camera::DEFAULT_DISTANCE,
        smoke_speed: 1.,
        audio_enabled: true,
        ..Default::default()
    };
    if let Ok(query) =
        web_sys::UrlSearchParams::new_with_str(&window.location().search().unwrap_or_default())
    {
        if let Some(seed) = query.get("seed") {
            options.seed = seed.parse()?;
        }
        if let Some(locale) = query.get("locale") {
            options.locale = Some(locale.parse()?);
        }
        if let Some(minute) = query.get("minute") {
            let minute = minute.parse::<u32>()?;
            if minute >= 1440 {
                return Err("minute must be 0..1439".into());
            }
            options.source_minute = Some(minute);
        }
        options.source_weather = query.get("weather");
    }
    let saved_locale = settings::SettingsStore::new(&options.settings_directory())
        .load()?
        .locale;
    survivors_i18n::set_locale(settings_runtime::resolve_locale(
        options.locale,
        saved_locale,
    ));
    options.selection.seed = options.seed;
    let package = wow_assets::WowPackage::load_menu(&options.data)?;
    if crate::web::UI_FONT.get().is_none() {
        let font = package.source.with_chain(|chain| {
            for path in [
                r"Fonts\ARKai_T.TTF",
                r"Fonts\ARKai_C.TTF",
                r"Fonts\ARHei.TTF",
            ] {
                if chain.contains(path) {
                    let bytes = chain.read(path)?;
                    crate::web::validate_ui_font(&bytes).map_err(anyhow::Error::msg)?;
                    return Ok(bytes);
                }
            }
            anyhow::bail!(
                "No package CJK font; the browser bootstrap must supply its OFL UI fallback"
            )
        })?;
        crate::web::UI_FONT
            .set(font)
            .map_err(|_| "The browser UI font is already installed")?;
    }
    options.package = Some(Arc::new(package));
    let title = options.window_title();
    OPTIONS
        .set(options)
        .map_err(|_| "The browser client is already running")?;
    App::new()
        .with_title(title)
        .with_settings(renderer_settings())
        .with_canvas_id("myth-survivors")
        .run::<Box<Game>>()?;
    Ok(())
}
