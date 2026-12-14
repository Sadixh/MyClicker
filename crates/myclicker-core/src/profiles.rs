//! Named profiles and the operations the profile menu offers.

use crate::model::ClickSettings;
use serde::{Deserialize, Serialize};
use std::fmt;

/// Longest profile name, in characters.
pub const MAX_NAME_CHARS: usize = 40;
/// Most profiles kept at once.
pub const MAX_PROFILES: usize = 100;
/// Name of the profile created on first run.
pub const DEFAULT_PROFILE_NAME: &str = "Default";

/// A named set of click settings.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Profile {
    /// Unique, user-visible name.
    pub name: String,
    /// The settings.
    #[serde(flatten)]
    pub click: ClickSettings,
}

impl Profile {
    /// A profile with default settings.
    pub fn new(name: impl Into<String>) -> Profile {
        Profile { name: name.into(), click: ClickSettings::default() }
    }
}

/// Why a profile operation was refused.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum ProfileError {
    /// The name is empty after trimming.
    EmptyName,
    /// The name is longer than [`MAX_NAME_CHARS`].
    NameTooLong,
    /// The name contains control characters.
    InvalidCharacters,
    /// Another profile already has this name (case-insensitive).
    DuplicateName(String),
    /// The last profile cannot be deleted.
    LastProfile,
    /// [`MAX_PROFILES`] reached.
    TooMany,
    /// No profile at that index.
    NotFound,
}

impl fmt::Display for ProfileError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            ProfileError::EmptyName => write!(f, "Enter a name"),
            ProfileError::NameTooLong => write!(f, "Use at most {MAX_NAME_CHARS} characters"),
            ProfileError::InvalidCharacters => write!(f, "The name contains invalid characters"),
            ProfileError::DuplicateName(n) => write!(f, "A profile named \"{n}\" already exists"),
            ProfileError::LastProfile => write!(f, "The last profile can't be deleted"),
            ProfileError::TooMany => write!(f, "You can keep up to {MAX_PROFILES} profiles"),
            ProfileError::NotFound => write!(f, "That profile no longer exists"),
        }
    }
}

impl std::error::Error for ProfileError {}

/// Trims and checks a profile name's own rules (not uniqueness).
pub fn clean_name(raw: &str) -> Result<String, ProfileError> {
    let name = raw.trim();
    if name.is_empty() {
        return Err(ProfileError::EmptyName);
    }
    if name.chars().count() > MAX_NAME_CHARS {
        return Err(ProfileError::NameTooLong);
    }
    if name.chars().any(|c| c.is_control() || c == '\u{FEFF}') {
        return Err(ProfileError::InvalidCharacters);
    }
    Ok(name.to_string())
}

/// The ordered list of profiles plus the active one. Never empty.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct ProfileSet {
    profiles: Vec<Profile>,
    active: usize,
}

impl Default for ProfileSet {
    fn default() -> Self {
        ProfileSet { profiles: vec![Profile::new(DEFAULT_PROFILE_NAME)], active: 0 }
    }
}

impl ProfileSet {
    /// Builds a set from loaded profiles, fixing what can be fixed:
    /// empty lists get a default profile, names are cleaned and made unique,
    /// extra profiles beyond the limit are dropped.
    pub fn from_loaded(mut profiles: Vec<Profile>, active_name: &str) -> (ProfileSet, bool) {
        let mut repaired = false;
        if profiles.len() > MAX_PROFILES {
            profiles.truncate(MAX_PROFILES);
            repaired = true;
        }
        let mut set = ProfileSet { profiles: Vec::with_capacity(profiles.len()), active: 0 };
        for p in profiles {
            let base = match clean_name(&p.name) {
                Ok(n) => n,
                Err(_) => {
                    repaired = true;
                    "Profile".to_string()
                }
            };
            let name = set.unique_name(&base, None);
            if name != p.name {
                repaired = true;
            }
            set.profiles.push(Profile { name, click: p.click });
        }
        if set.profiles.is_empty() {
            set.profiles.push(Profile::new(DEFAULT_PROFILE_NAME));
            repaired = true;
        }
        set.active = set.position(active_name).unwrap_or(0);
        (set, repaired)
    }

    /// All profiles in order.
    pub fn all(&self) -> &[Profile] {
        &self.profiles
    }

    /// Index of the active profile.
    pub fn active_index(&self) -> usize {
        self.active
    }

    /// The active profile.
    pub fn active(&self) -> &Profile {
        &self.profiles[self.active]
    }

    /// Mutable access to the active profile's settings.
    pub fn active_click_mut(&mut self) -> &mut ClickSettings {
        &mut self.profiles[self.active].click
    }

    /// Number of profiles.
    pub fn len(&self) -> usize {
        self.profiles.len()
    }

    /// Always false; a set holds at least one profile.
    pub fn is_empty(&self) -> bool {
        false
    }

    /// Index of the profile with this name (case-insensitive).
    pub fn position(&self, name: &str) -> Option<usize> {
        let lower = name.trim().to_lowercase();
        self.profiles.iter().position(|p| p.name.to_lowercase() == lower)
    }

    /// Makes `index` the active profile.
    pub fn select(&mut self, index: usize) -> Result<(), ProfileError> {
        if index >= self.profiles.len() {
            return Err(ProfileError::NotFound);
        }
        self.active = index;
        Ok(())
    }

    /// Returns `base`, or `base 2`, `base 3`, ... whichever is free.
    /// `except` is ignored when checking (used when renaming in place).
    pub fn unique_name(&self, base: &str, except: Option<usize>) -> String {
        let taken = |n: &str| {
            let lower = n.to_lowercase();
            self.profiles.iter().enumerate().any(|(i, p)| Some(i) != except && p.name.to_lowercase() == lower)
        };
        if !taken(base) {
            return base.to_string();
        }
        for n in 2.. {
            let suffix = format!(" {n}");
            let mut stem: String = base.to_string();
            while stem.chars().count() + suffix.chars().count() > MAX_NAME_CHARS {
                stem.pop();
            }
            let candidate = format!("{}{suffix}", stem.trim_end());
            if !taken(&candidate) {
                return candidate;
            }
        }
        unreachable!("an unused name always exists")
    }

    fn check_new_name(&self, raw: &str, except: Option<usize>) -> Result<String, ProfileError> {
        let name = clean_name(raw)?;
        let lower = name.to_lowercase();
        if let Some(existing) =
            self.profiles.iter().enumerate().find(|(i, p)| Some(*i) != except && p.name.to_lowercase() == lower)
        {
            return Err(ProfileError::DuplicateName(existing.1.name.clone()));
        }
        Ok(name)
    }

    /// Adds a profile with default settings and activates it.
    /// With no name, picks "Profile N".
    pub fn create(&mut self, name: Option<&str>) -> Result<usize, ProfileError> {
        if self.profiles.len() >= MAX_PROFILES {
            return Err(ProfileError::TooMany);
        }
        let name = match name {
            Some(n) => self.check_new_name(n, None)?,
            None => self.unique_name("Profile", None),
        };
        self.profiles.push(Profile::new(name));
        self.active = self.profiles.len() - 1;
        Ok(self.active)
    }

    /// Copies the profile at `index` right after it and activates the copy.
    pub fn duplicate(&mut self, index: usize) -> Result<usize, ProfileError> {
        if self.profiles.len() >= MAX_PROFILES {
            return Err(ProfileError::TooMany);
        }
        let source = self.profiles.get(index).ok_or(ProfileError::NotFound)?.clone();
        let base = format!("{} copy", source.name);
        let base: String = base.chars().take(MAX_NAME_CHARS).collect();
        let name = self.unique_name(base.trim_end(), None);
        self.profiles.insert(index + 1, Profile { name, click: source.click });
        self.active = index + 1;
        Ok(self.active)
    }

    /// Renames the profile at `index`.
    pub fn rename(&mut self, index: usize, new_name: &str) -> Result<(), ProfileError> {
        if index >= self.profiles.len() {
            return Err(ProfileError::NotFound);
        }
        let name = self.check_new_name(new_name, Some(index))?;
        self.profiles[index].name = name;
        Ok(())
    }

    /// Deletes the profile at `index`. The active profile moves to a neighbour.
    pub fn delete(&mut self, index: usize) -> Result<Profile, ProfileError> {
        if index >= self.profiles.len() {
            return Err(ProfileError::NotFound);
        }
        if self.profiles.len() == 1 {
            return Err(ProfileError::LastProfile);
        }
        let removed = self.profiles.remove(index);
        if self.active > index || self.active >= self.profiles.len() {
            self.active = self.active.saturating_sub(1);
        }
        Ok(removed)
    }

    /// Resets the profile at `index` to default settings, keeping its name.
    pub fn reset(&mut self, index: usize) -> Result<(), ProfileError> {
        let p = self.profiles.get_mut(index).ok_or(ProfileError::NotFound)?;
        p.click = ClickSettings::default();
        Ok(())
    }

    /// Appends imported profiles, renaming on name clashes ("Name 2").
    /// Returns the names actually used. Stops at [`MAX_PROFILES`].
    pub fn import(&mut self, incoming: Vec<Profile>) -> Result<Vec<String>, ProfileError> {
        if self.profiles.len() + incoming.len() > MAX_PROFILES {
            return Err(ProfileError::TooMany);
        }
        let mut names = Vec::with_capacity(incoming.len());
        for p in incoming {
            let base = clean_name(&p.name)?;
            let name = self.unique_name(&base, None);
            names.push(name.clone());
            self.profiles.push(Profile { name, click: p.click });
        }
        Ok(names)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::model::MouseButton;

    #[test]
    fn default_set_has_one_profile() {
        let s = ProfileSet::default();
        assert_eq!(s.len(), 1);
        assert_eq!(s.active().name, "Default");
    }

    #[test]
    fn create_rename_duplicate_delete() {
        let mut s = ProfileSet::default();
        assert_eq!(s.create(None), Ok(1));
        assert_eq!(s.active().name, "Profile");
        assert_eq!(s.create(None), Ok(2));
        assert_eq!(s.active().name, "Profile 2");
        assert_eq!(s.create(Some("  Farming  ")), Ok(3));
        assert_eq!(s.active().name, "Farming");
        assert_eq!(s.create(Some("farming")), Err(ProfileError::DuplicateName("Farming".into())));
        s.active_click_mut().button = MouseButton::Right;
        assert_eq!(s.duplicate(3), Ok(4));
        assert_eq!(s.active().name, "Farming copy");
        assert_eq!(s.active().click.button, MouseButton::Right);
        assert_eq!(s.duplicate(3), Ok(4));
        assert_eq!(s.active().name, "Farming copy 2");
        assert_eq!(s.rename(4, "FARMING COPY 2"), Ok(())); // same profile, new case
        assert_eq!(s.rename(4, "Default"), Err(ProfileError::DuplicateName("Default".into())));
        assert_eq!(s.rename(4, ""), Err(ProfileError::EmptyName));
        assert_eq!(s.rename(4, "a\u{7}b"), Err(ProfileError::InvalidCharacters));
        assert_eq!(s.rename(4, &"x".repeat(41)), Err(ProfileError::NameTooLong));
        assert_eq!(s.rename(9, "x"), Err(ProfileError::NotFound));
        // Delete the active (last) profile: active moves to the new last.
        s.select(5).unwrap();
        s.delete(5).unwrap();
        assert_eq!(s.active_index(), 4);
        // Delete one before the active one: active index shifts, same profile.
        let active_name = s.active().name.clone();
        s.delete(0).unwrap();
        assert_eq!(s.active().name, active_name);
    }

    #[test]
    fn cannot_delete_last_or_exceed_limit() {
        let mut s = ProfileSet::default();
        assert_eq!(s.delete(0), Err(ProfileError::LastProfile));
        for _ in 1..MAX_PROFILES {
            s.create(None).unwrap();
        }
        assert_eq!(s.create(None), Err(ProfileError::TooMany));
        assert_eq!(s.duplicate(0), Err(ProfileError::TooMany));
    }

    #[test]
    fn reset_keeps_name() {
        let mut s = ProfileSet::default();
        s.active_click_mut().button = MouseButton::Middle;
        s.reset(0).unwrap();
        assert_eq!(s.active().click, ClickSettings::default());
        assert_eq!(s.active().name, "Default");
    }

    #[test]
    fn unique_names_respect_length_limit() {
        let mut s = ProfileSet::default();
        let long = "y".repeat(MAX_NAME_CHARS);
        s.create(Some(&long)).unwrap();
        let next = s.unique_name(&long, None);
        assert_eq!(next.chars().count(), MAX_NAME_CHARS);
        assert!(next.ends_with(" 2"));
        let i = s.duplicate(1).unwrap();
        assert!(s.all()[i].name.chars().count() <= MAX_NAME_CHARS);
    }

    #[test]
    fn import_renames_clashes() {
        let mut s = ProfileSet::default();
        let names = s.import(vec![Profile::new("Default"), Profile::new("Other"), Profile::new("other")]).unwrap();
        assert_eq!(names, vec!["Default 2", "Other", "other 2"]);
        assert_eq!(s.len(), 4);
        assert_eq!(s.active_index(), 0);
    }

    #[test]
    fn from_loaded_repairs() {
        let (s, repaired) = ProfileSet::from_loaded(vec![], "x");
        assert!(repaired);
        assert_eq!(s.active().name, "Default");
        let (s, repaired) = ProfileSet::from_loaded(
            vec![Profile::new("A"), Profile::new("a"), Profile::new(" "), Profile::new("B")],
            "b",
        );
        assert!(repaired);
        let names: Vec<_> = s.all().iter().map(|p| p.name.as_str()).collect();
        assert_eq!(names, vec!["A", "a 2", "Profile", "B"]);
        assert_eq!(s.active().name, "B");
        let (s, repaired) = ProfileSet::from_loaded(vec![Profile::new("Solo")], "Solo");
        assert!(!repaired);
        assert_eq!(s.active_index(), 0);
    }
}
