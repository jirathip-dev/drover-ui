use std::io::{Error, ErrorKind, Result};
use std::path::{Path, PathBuf};

const LABEL: &str = "com.jirathip.drover.desktop.login";

#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct LoginItem {
    plist: PathBuf,
    bundle: PathBuf,
}

impl LoginItem {
    #[must_use]
    pub(crate) fn new(home: &Path, bundle: &Path) -> Option<Self> {
        let temporary = bundle.starts_with("/Volumes") || bundle.iter().any(|part| part == "AppTranslocation");
        (!home.as_os_str().is_empty() && bundle.is_absolute() && !temporary).then(|| Self {
            plist: home.join("Library/LaunchAgents").join(format!("{LABEL}.plist")),
            bundle: bundle.to_path_buf(),
        })
    }

    #[must_use]
    pub(crate) fn is_enabled(&self) -> bool {
        self.contents()
            .is_some_and(|want| std::fs::read_to_string(&self.plist).is_ok_and(|have| have == want))
    }

    pub(crate) fn set_enabled(&self, enabled: bool) -> Result<()> {
        if !enabled {
            return match std::fs::remove_file(&self.plist) {
                Err(err) if err.kind() != ErrorKind::NotFound => Err(err),
                _ => Ok(()),
            };
        }
        let contents = self
            .contents()
            .ok_or_else(|| Error::new(ErrorKind::InvalidInput, "the app path is not valid UTF-8"))?;
        if let Some(dir) = self.plist.parent() {
            std::fs::create_dir_all(dir)?;
        }
        let staged = self.plist.with_extension("tmp");
        std::fs::write(&staged, contents)?;
        std::fs::rename(&staged, &self.plist)
    }

    fn contents(&self) -> Option<String> {
        let bundle = self
            .bundle
            .to_str()?
            .replace('&', "&amp;")
            .replace('<', "&lt;")
            .replace('>', "&gt;");
        Some(format!(
            r#"<?xml version="1.0" encoding="UTF-8"?>
<!DOCTYPE plist PUBLIC "-//Apple//DTD PLIST 1.0//EN" "http://www.apple.com/DTDs/PropertyList-1.0.dtd">
<plist version="1.0">
<dict>
	<key>Label</key>
	<string>{LABEL}</string>
	<key>ProgramArguments</key>
	<array>
		<string>/usr/bin/open</string>
		<string>{bundle}</string>
	</array>
	<key>RunAtLoad</key>
	<true/>
</dict>
</plist>
"#
        ))
    }
}
