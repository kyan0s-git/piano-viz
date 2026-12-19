use crate::AudioError;
use rustysynth::SoundFont;
use std::path::Path;
use std::sync::{Arc, OnceLock};

/// Which instrument the built-in piano turned out to be.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Builtin {
    /// The sampled concert grand (see [`crate::grand`]).
    Grand,
    /// The synthesized piano: used when the grand's samples aren't found.
    Generated,
}

/// The built-in piano. Built on first use and shared for the life of the
/// process.
static FONT: OnceLock<(Arc<SoundFont>, Builtin)> = OnceLock::new();

fn builtin() -> &'static (Arc<SoundFont>, Builtin) {
    FONT.get_or_init(|| {
        let grand = crate::grand::find()
            .and_then(|p| std::fs::read(p).ok())
            .and_then(|b| crate::grand::soundfont(&b).ok())
            .and_then(|sf| SoundFont::new(&mut std::io::Cursor::new(sf)).ok());
        match grand {
            Some(f) => (Arc::new(f), Builtin::Grand),
            None => {
                let bytes = crate::piano::soundfont();
                let f = SoundFont::new(&mut std::io::Cursor::new(bytes))
                    .expect("generated SoundFont is valid");
                (Arc::new(f), Builtin::Generated)
            }
        }
    })
}

pub fn builtin_font() -> Arc<SoundFont> {
    builtin().0.clone()
}

/// Which built-in piano this is, once it has been loaded.
pub fn builtin_kind() -> Option<Builtin> {
    FONT.get().map(|b| b.1)
}

/// Whether `font` is the built-in piano, and which one.
pub fn is_builtin(font: &Arc<SoundFont>) -> Option<Builtin> {
    FONT.get().filter(|(f, _)| Arc::ptr_eq(f, font)).map(|b| b.1)
}

/// Load a user SoundFont (SF2).
pub fn load_font(path: impl AsRef<Path>) -> Result<Arc<SoundFont>, AudioError> {
    let path = path.as_ref();
    let file = std::fs::File::open(path)
        .map_err(|e| AudioError::SoundFont(format!("{}: {e}", path.display())))?;
    let mut reader = std::io::BufReader::new(file);
    SoundFont::new(&mut reader)
        .map(Arc::new)
        .map_err(|e| AudioError::SoundFont(format!("{}: {e:?}", path.display())))
}

/// Whether a font has a drum kit (bank 128), so percussion is worth playing.
pub fn has_drums(font: &SoundFont) -> bool {
    font.get_presets().iter().any(|p| p.get_bank_number() == 128)
}
