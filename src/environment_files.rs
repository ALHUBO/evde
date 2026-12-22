use std::ffi::{OsStr, OsString};
use std::fs;
use std::io;
use std::path::{Component, Path};

pub const ENV_FILE: &str = ".env";

pub struct EnvironmentFiles {
    pub has_env: bool,
    pub variants: Vec<OsString>,
}

impl EnvironmentFiles {
    pub fn read(directory: &Path) -> io::Result<Self> {
        let has_env = match fs::metadata(directory.join(ENV_FILE)) {
            Ok(metadata) => metadata.is_file(),
            Err(error) if error.kind() == io::ErrorKind::NotFound => false,
            Err(error) => return Err(error),
        };

        let mut variants = Vec::new();
        for entry in fs::read_dir(directory)? {
            let entry = entry?;
            let name = entry.file_name();
            if is_variant(&name) && entry.file_type()?.is_file() {
                variants.push(name);
            }
        }
        variants.sort();
        Ok(Self { has_env, variants })
    }
}

fn is_variant(name: &OsStr) -> bool {
    let path = Path::new(name);
    matches!(path.components().next(), Some(Component::Normal(component)) if component == name)
        && name != ENV_FILE
        && name.to_string_lossy().starts_with(ENV_FILE)
}

fn rename_to_vacant(source: &Path, destination: &Path) -> io::Result<()> {
    match fs::symlink_metadata(destination) {
        Ok(_) => Err(io::Error::new(
            io::ErrorKind::AlreadyExists,
            format!("{} is already occupied", destination.display()),
        )),
        Err(error) if error.kind() == io::ErrorKind::NotFound => fs::rename(source, destination),
        Err(error) => Err(error),
    }
}

pub fn activate_variant(directory: &Path, name: &OsStr) -> io::Result<()> {
    if !is_variant(name) {
        return Err(io::Error::new(
            io::ErrorKind::InvalidInput,
            "Invalid variant name",
        ));
    }

    let variant = directory.join(name);
    let active = directory.join(ENV_FILE);
    if !fs::symlink_metadata(&variant)?.is_file() {
        return Err(io::Error::new(
            io::ErrorKind::InvalidInput,
            "The variant is no longer a regular file",
        ));
    }

    match fs::symlink_metadata(&active) {
        Ok(metadata) if metadata.is_file() => {}
        Ok(_) => {
            return Err(io::Error::new(
                io::ErrorKind::InvalidInput,
                ".env is not a regular file",
            ));
        }
        Err(error) if error.kind() == io::ErrorKind::NotFound => {
            return rename_to_vacant(&variant, &active);
        }
        Err(error) => return Err(error),
    }

    let temporary = tempfile::Builder::new()
        .prefix(".env-swap-")
        .tempdir_in(directory)?;
    let backup = temporary.path().join(ENV_FILE);
    fs::rename(&active, &backup)?;

    if let Err(error) = rename_to_vacant(&variant, &active) {
        if let Err(rollback) = rename_to_vacant(&backup, &active) {
            return Err(retain_backup(temporary, error, rollback));
        }
        return Err(error);
    }
    if let Err(error) = rename_to_vacant(&backup, &variant) {
        let rollback =
            rename_to_vacant(&active, &variant).and_then(|()| rename_to_vacant(&backup, &active));
        if let Err(rollback) = rollback {
            return Err(retain_backup(temporary, error, rollback));
        }
        return Err(error);
    }
    Ok(())
}

fn retain_backup(temporary: tempfile::TempDir, error: io::Error, rollback: io::Error) -> io::Error {
    let backup = temporary.keep().join(ENV_FILE);
    io::Error::other(format!(
        "{error}. Could not restore the previous names: {rollback}. The original .env is saved in {}",
        backup.display(),
    ))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn lists_only_variants_and_swaps_the_selected_file() -> io::Result<()> {
        let directory = tempfile::tempdir()?;
        let path = directory.path();
        fs::write(path.join(".env"), "KEY=active\n")?;
        fs::write(path.join(".env.example"), "KEY=example\n")?;
        fs::write(path.join(".env.local"), "KEY=local\n")?;
        fs::write(path.join("package.json"), "{}")?;
        fs::create_dir(path.join(".env.folder"))?;

        let files = EnvironmentFiles::read(path)?;
        assert!(files.has_env);
        assert_eq!(files.variants, [".env.example", ".env.local"]);

        activate_variant(path, OsStr::new(".env.example"))?;
        assert_eq!(fs::read_to_string(path.join(".env"))?, "KEY=example\n");
        assert_eq!(
            fs::read_to_string(path.join(".env.example"))?,
            "KEY=active\n"
        );
        assert_eq!(fs::read_to_string(path.join(".env.local"))?, "KEY=local\n");
        Ok(())
    }

    #[test]
    fn promotes_a_variant_when_the_active_file_is_missing() -> io::Result<()> {
        let directory = tempfile::tempdir()?;
        let path = directory.path();
        let variant = path.join(".env.dev");
        fs::write(&variant, "MODE=dev\n")?;
        fs::create_dir(path.join(".env"))?;
        assert!(activate_variant(path, OsStr::new(".env.dev")).is_err());
        assert_eq!(fs::read_to_string(&variant)?, "MODE=dev\n");
        fs::remove_dir(path.join(".env"))?;

        activate_variant(path, OsStr::new(".env.dev"))?;
        assert_eq!(fs::read_to_string(path.join(".env"))?, "MODE=dev\n");
        assert!(!variant.exists());
        Ok(())
    }
}
