use serde::{Deserialize, Serialize};
use std::{env, fs, io, io::Write, path::PathBuf};

#[derive(Clone, Copy, Serialize, Deserialize)]
pub struct Layout {
    pub offset: [i32; 2],
    pub opacity: u8,
}

#[derive(Serialize, Deserialize)]
pub struct OverlaySettings {
    pub enabled: bool,
    #[serde(default)]
    pub phase_alerts: bool,
    #[serde(default)]
    pub alert_sound: bool,
    pub profile: usize,
    layouts: [Layout; 3],
}

impl Default for OverlaySettings {
    fn default() -> Self {
        Self {
            enabled: false,
            phase_alerts: false,
            alert_sound: false,
            profile: 0,
            layouts: [Layout {
                offset: [24, 32],
                opacity: 226,
            }; 3],
        }
    }
}

impl OverlaySettings {
    pub fn current(&self) -> &Layout {
        &self.layouts[self.profile]
    }

    pub fn current_mut(&mut self) -> &mut Layout {
        &mut self.layouts[self.profile]
    }

    pub fn load() -> Self {
        let mut settings = path()
            .and_then(|path| fs::read(path).ok())
            .and_then(|data| serde_json::from_slice::<Self>(&data).ok())
            .unwrap_or_default();
        settings.profile = settings.profile.min(settings.layouts.len() - 1);
        for layout in &mut settings.layouts {
            layout.offset = layout.offset.map(|offset| offset.clamp(0, 500));
            layout.opacity = layout.opacity.max(96);
        }
        settings
    }

    pub fn save(&self) -> io::Result<()> {
        let Some(path) = path() else { return Ok(()) };
        let parent = path.parent().ok_or_else(|| {
            io::Error::new(
                io::ErrorKind::InvalidInput,
                "Overlay settings directory missing",
            )
        })?;
        fs::create_dir_all(parent)?;
        let mut output = tempfile::NamedTempFile::new_in(parent)?;
        serde_json::to_writer(&mut output, self)?;
        output.flush()?;
        output.persist(path)?;
        Ok(())
    }
}

fn path() -> Option<PathBuf> {
    env::var_os("LOCALAPPDATA")
        .map(|path| PathBuf::from(path).join("TavernTrace/overlay-settings.json"))
}
