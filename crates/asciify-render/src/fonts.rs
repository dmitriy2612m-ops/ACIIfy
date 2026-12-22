use fontdue::{Font, FontSettings};
use std::cell::RefCell;
use std::path::PathBuf;
use std::sync::{Arc, LazyLock};

const JETBRAINS_MONO: &[u8] = include_bytes!("../../../assets/fonts/JetBrainsMono-Regular.ttf");
const NOTO_SYMBOLS2: &[u8] = include_bytes!("../../../assets/fonts/NotoSansSymbols2-Regular.ttf");

static MONO: LazyLock<Arc<Font>> = LazyLock::new(|| {
    Arc::new(Font::from_bytes(JETBRAINS_MONO, Default::default()).expect("bundled JetBrains Mono"))
});
static SYMBOLS: LazyLock<Arc<Font>> = LazyLock::new(|| {
    Arc::new(Font::from_bytes(NOTO_SYMBOLS2, Default::default()).expect("bundled Noto Symbols"))
});
fn directories() -> impl Iterator<Item = PathBuf> {
    [
        std::env::var_os("WINDIR").map(|d| PathBuf::from(d).join("Fonts")),
        std::env::var_os("LOCALAPPDATA").map(|d| PathBuf::from(d).join(r"Microsoft\Windows\Fonts")),
    ]
    .into_iter()
    .flatten()
}

fn supported(name: &str) -> bool {
    name.rsplit_once('.')
        .is_some_and(|(_, ext)| matches!(ext.to_ascii_lowercase().as_str(), "ttf" | "ttc" | "otf"))
}

pub fn installed_fonts() -> Vec<String> {
    let mut names: Vec<_> = directories()
        .filter_map(|dir| std::fs::read_dir(dir).ok())
        .flatten()
        .flatten()
        .filter_map(|entry| entry.file_name().into_string().ok())
        .filter(|s| supported(s))
        .collect();
    names.sort_by_cached_key(|name| name.to_lowercase());
    names.dedup();
    names
}

fn read_font(name: &str) -> Option<Arc<Font>> {
    if !supported(name) || name.contains([':', '/', '\\']) {
        return None;
    }
    directories().find_map(|dir| {
        let path = dir.join(name);
        let info = std::fs::metadata(&path).ok()?;
        if !info.is_file() || info.len() > 32 * 1024 * 1024 {
            return None;
        }
        let data = std::fs::read(path).ok()?;
        let settings = FontSettings {
            load_substitutions: false,
            ..Default::default()
        };
        std::panic::catch_unwind(|| Font::from_bytes(data, settings))
            .ok()?
            .ok()
            .map(Arc::new)
    })
}

pub(crate) struct Fonts {
    pub primary: Arc<Font>,
    fallback: Arc<Font>,
    japanese: Option<Arc<Font>>,
}

impl Fonts {
    pub fn new(name: &str, braille: bool, chars: &[char]) -> Self {
        let fallback = if braille {
            SYMBOLS.clone()
        } else {
            MONO.clone()
        };
        // The preview can rebuild its atlas every time a slider moves.
        // Retain at most one selected system face per rendering thread.
        thread_local! {
            static LAST:RefCell<(String,Option<Arc<Font>>)>=RefCell::default();
        }
        let primary = LAST.with_borrow_mut(|last| {
            if last.0 != name {
                *last = (name.to_owned(), read_font(name));
            }
            last.1.clone().unwrap_or_else(|| fallback.clone())
        });
        static JAPANESE: LazyLock<Option<Arc<Font>>> =
            LazyLock::new(|| read_font("msgothic.ttc").or_else(|| read_font("meiryo.ttc")));
        let japanese = if chars.iter().any(|&ch| {
            ('\u{ff61}'..='\u{ff9f}').contains(&ch) && primary.lookup_glyph_index(ch) == 0
        }) {
            JAPANESE.clone()
        } else {
            None
        };
        Self {
            primary,
            fallback,
            japanese,
        }
    }
    pub fn for_char(&self, ch: char) -> &Font {
        if self.primary.lookup_glyph_index(ch) != 0 {
            return &self.primary;
        }
        if self.fallback.lookup_glyph_index(ch) != 0 {
            return &self.fallback;
        }
        if let Some(font) = &self.japanese
            && font.lookup_glyph_index(ch) != 0
        {
            return font;
        }
        if SYMBOLS.lookup_glyph_index(ch) != 0 {
            return &SYMBOLS;
        }
        &MONO
    }
}
