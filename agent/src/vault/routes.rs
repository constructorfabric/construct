//! A source is exclusively owned once assigned. Moving its switch must never
//! replay its entire history into a second database on the next first scan.
use super::{Space, WORKER};
use crate::settings::Settings;
use serde::{Deserialize, Serialize};
use std::{collections::BTreeMap, fs, io, path::Path};

pub(super) type Map = BTreeMap<String, Space>;

#[derive(Default, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub(super) struct Routes {
    pub owners: Map,
    pub routes: Map,
}

const FILE: &str = "sources.json";

impl Routes {
    pub fn read(root: &Path) -> io::Result<Self> {
        match fs::read(root.join(FILE)) {
            Ok(bytes) => Ok(serde_json::from_slice(&bytes)?),
            Err(e) if e.kind() == io::ErrorKind::NotFound => Ok(Self::default()),
            Err(e) => Err(e),
        }
    }

    pub fn save(&self, root: &Path, routes: Map) -> io::Result<Self> {
        let mut owners = self.owners.clone();
        for (tool, space) in &routes {
            if !(crate::settings::TOOLS.contains(&tool.as_str()) || tool == "screen")
                || *space == Space::Review
                || owners
                    .insert(tool.clone(), *space)
                    .is_some_and(|old| old != *space)
            {
                return Err(io::ErrorKind::InvalidInput.into());
            }
        }
        let next = Self { owners, routes };
        crate::host::write_private(&root.join(FILE), &serde_json::to_vec(&next)?)?;
        Ok(next)
    }

    fn permits(&self, space: Space, tool: &str) -> bool {
        self.owners.get(tool) == Some(&space) && self.routes.get(tool) == Some(&space)
    }

    pub fn enabled(&self, space: Space, mount: &Path) -> io::Result<Vec<String>> {
        let settings = Settings::open(&mount.join("config/construct"))?;
        Ok(crate::settings::TOOLS
            .into_iter()
            .filter(|tool| self.permits(space, tool) && settings.collects(tool))
            .map(str::to_owned)
            .collect())
    }
}

/// Used for live readers, dashboard setup, and screen/website sampling. A private
/// chat belongs to this worker even if no external source was assigned.
pub(crate) fn allows(tool: &str) -> bool {
    let Some((root, space)) = WORKER.get() else {
        return true;
    };
    if tool == crate::chat::SOURCE {
        return true;
    }
    let name = if tool == connectors::SCREEN_TEXT {
        "screen"
    } else {
        tool
    };
    Routes::read(root).is_ok_and(|r| r.permits(*space, name))
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn unassigned_and_reassigned_sources_are_denied() -> io::Result<()> {
        let root = std::env::temp_dir().join(crate::host::generate_token()?);
        fs::create_dir(&root)?;
        let routes = Routes::read(&root)?;
        assert!(!routes.permits(Space::Work, "codex"));
        let assigned = routes.save(&root, Map::from([("codex".into(), Space::Personal)]))?;
        assert!(assigned.permits(Space::Personal, "codex"));
        assert!(!assigned.permits(Space::Work, "codex"));
        let off = assigned.save(&root, Map::new())?;
        assert!(
            off.save(&root, Map::from([("codex".into(), Space::Work)]))
                .is_err()
        );
        assert!(!Routes::read(&root)?.permits(Space::Personal, "codex"));
        assert!(
            off.save(&root, Map::from([("screen".into(), Space::Review)]))
                .is_err()
        );
        fs::remove_dir_all(root)
    }
}
