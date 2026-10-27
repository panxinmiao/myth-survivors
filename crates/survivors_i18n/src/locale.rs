use std::{
    fmt,
    str::FromStr,
    sync::atomic::{AtomicU8, Ordering},
};

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, PartialOrd, Ord, Hash)]
#[repr(u8)]
pub enum Locale {
    #[default]
    ZhCn = 0,
    EnUs = 1,
}

impl Locale {
    pub const ALL: [Self; 2] = [Self::ZhCn, Self::EnUs];

    pub const fn code(self) -> &'static str {
        match self {
            Self::ZhCn => "zh-CN",
            Self::EnUs => "en-US",
        }
    }

    /// Native language names stay recognizable when another locale is active.
    pub const fn label(self) -> &'static str {
        match self {
            Self::ZhCn => "简体中文",
            Self::EnUs => "English",
        }
    }
}

impl fmt::Display for Locale {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(self.code())
    }
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct ParseLocaleError(pub String);

impl fmt::Display for ParseLocaleError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(
            f,
            "unsupported locale {:?}; expected zh-CN or en-US",
            self.0
        )
    }
}
impl std::error::Error for ParseLocaleError {}

impl FromStr for Locale {
    type Err = ParseLocaleError;
    fn from_str(value: &str) -> Result<Self, Self::Err> {
        match value.to_ascii_lowercase().replace('_', "-").as_str() {
            "zh" | "zh-cn" => Ok(Self::ZhCn),
            "en" | "en-us" => Ok(Self::EnUs),
            _ => Err(ParseLocaleError(value.to_owned())),
        }
    }
}

static CURRENT: AtomicU8 = AtomicU8::new(Locale::ZhCn as u8);

pub fn current_locale() -> Locale {
    match CURRENT.load(Ordering::Relaxed) {
        1 => Locale::EnUs,
        _ => Locale::ZhCn,
    }
}

pub fn set_locale(locale: Locale) {
    CURRENT.store(locale as u8, Ordering::Relaxed);
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn locale_codes_are_stable_and_unknown_values_are_rejected() {
        assert_eq!(Locale::default(), Locale::ZhCn);
        for locale in Locale::ALL {
            assert_eq!(locale.code().parse::<Locale>().unwrap(), locale);
        }
        assert_eq!("en".parse::<Locale>().unwrap(), Locale::EnUs);
        assert_eq!("ZH_cn".parse::<Locale>().unwrap(), Locale::ZhCn);
        assert!("fr-FR".parse::<Locale>().is_err());
        // Do not mutate the process locale in parallel unit tests. Production
        // owns it at the accepted application/settings boundary.
    }
}
