//! Passphrase-protected local storage. The keyring holds only the Argon2 secret.
use aes_gcm::aead::{AeadInPlace, KeyInit};
use aes_gcm::{Aes256Gcm, Nonce, Tag};
use anyhow::{Context, Result, anyhow, ensure};
use argon2::{Algorithm, Argon2, Block, Params, Version};
use rand::RngCore;
use rand::rngs::OsRng;
use rustix::fs::{self, AtFlags, FlockOperation, Mode, OFlags};
use rustix::io::Errno;
use rustix::process;
use serde_json::Value;
use std::fs::File;
use std::io::{Read, Write};
use std::os::unix::fs::MetadataExt;
use std::path::{Component, Path, PathBuf};
use std::process::{Command, Stdio};
use std::sync::Arc;
use zeroize::Zeroizing;

const WORKSPACES: [&str; 2] = ["sandbox", "production"];
const KEY_FILE: &str = "vault.key";
const KEY_VERSION: &[u8] = b"ClearDueKey1";
const DATA_VERSION: &[u8] = b"ClearDueData1";
const SALT_LEN: usize = 16;
const HEADER_LEN: usize = 12 + 16; // Nonce followed by authentication tag.
type Key = Zeroizing<[u8; 32]>;

pub struct Vault {
    pub dir: PathBuf,
    pub env: String,
    master: Arc<Key>,
}

pub const LOCK_MINUTES: [u32; 7] = [1, 5, 10, 15, 30, 60, 120];

pub fn lock_minutes(dir: &Path) -> u32 {
    let read = || -> Option<u32> {
        let file = open_file(dir, "lock-minutes").ok()??;
        let mut text = String::new();
        file.take(16).read_to_string(&mut text).ok()?;
        text.parse().ok()
    };
    read().filter(|n| LOCK_MINUTES.contains(n)).unwrap_or(15)
}

pub fn save_lock_minutes(dir: &Path, minutes: u32) -> Result<()> {
    ensure!(LOCK_MINUTES.contains(&minutes), "Invalid lock time.");
    atomic_write(&dir.join("lock-minutes"), &[minutes.to_string().as_bytes()])
}

impl Vault {
    pub fn selected_environment(dir: &Path) -> Result<Option<String>> {
        let Some(file) = open_file(dir, "environment")? else {
            return Ok(None);
        };
        let mut env = String::new();
        file.take(32).read_to_string(&mut env)?;
        ensure!(env.len() < 32, "Invalid workspace selection.");
        Ok(Some(env.trim().into()))
    }

    pub fn needs_setup(dir: &Path) -> Result<bool> {
        if open_file(dir, KEY_FILE)?.is_some() {
            return Ok(false);
        }
        for env in WORKSPACES {
            if let Some(mut file) = open_file(dir, &format!("{env}.enc"))? {
                let mut header = [0; HEADER_LEN];
                file.read_exact(&mut header)
                    .context("Incomplete LedgerAhead vault.")?;
                ensure!(
                    !header.starts_with(DATA_VERSION),
                    "Missing vault.key. Restore it from the matching LedgerAhead backup."
                );
            }
        }
        Ok(true)
    }

    /// Creates a lock once, or opens the existing lock and resumes any interrupted migration.
    pub fn unlock(dir: PathBuf, env: &str, passphrase: &[u8], setup: bool) -> Result<Self> {
        ensure!(WORKSPACES.contains(&env), "Choose Sandbox or Production.");
        ensure!(
            !passphrase.is_empty() && passphrase.len() <= 1024,
            "Invalid passphrase length."
        );
        if setup {
            ensure!(
                std::str::from_utf8(passphrase)?.trim().chars().count() >= 14,
                "Use at least 14 characters for your passphrase."
            );
        }

        let lock = private_directory(&dir)?;
        fs::flock(&lock, FlockOperation::NonBlockingLockExclusive)
            .context("LedgerAhead is already unlocking this vault.")?;
        ensure!(
            setup == Self::needs_setup(&dir)?,
            "Vault setup changed. Reopen LedgerAhead."
        );

        let (master, wrapping, salt, pending) = if setup {
            let salt = rand::random::<[u8; SALT_LEN]>();
            let secret = random_key()?;
            let wrapping = wrapping_key(passphrase, &salt, &secret)?;
            let master = random_key()?;
            // Authenticate every old vault before publishing the key or replacing any data.
            let changes = migrate(&dir, &master, None)?;
            let attrs = ["app", "cleardue", "installation", &hex::encode(salt)];
            store_secret(&attrs, &secret)?;
            ensure!(
                lookup_secret(&attrs)? == secret,
                "Could not verify the new keyring entry."
            );
            let pending = changes
                .iter()
                .fold(0, |mask, (index, _)| mask | (1 << index));
            write_key(&dir, &salt, &wrapping, &master, pending)?;
            for (index, data) in changes {
                atomic_write(&dir.join(format!("{}.enc", WORKSPACES[index])), &[&data])?;
            }
            (master, wrapping, salt, pending)
        } else {
            let mut data = read_file(&dir, KEY_FILE)?;
            ensure!(
                data.starts_with(KEY_VERSION)
                    && data.len() == KEY_VERSION.len() + SALT_LEN + HEADER_LEN + 33,
                "Invalid vault.key. Restore the matching LedgerAhead backup."
            );
            let (salt, body) = data[KEY_VERSION.len()..].split_at_mut(SALT_LEN);
            let salt: [u8; SALT_LEN] = (&*salt).try_into()?;
            let secret = lookup_secret(&["app", "cleardue", "installation", &hex::encode(salt)])?;
            let wrapping = wrapping_key(passphrase, &salt, &secret)?;
            let payload = decrypt(&wrapping, KEY_VERSION, body)
                .context("Cannot unlock LedgerAhead. Check the passphrase and desktop keyring.")?;
            let mut master = Key::default();
            master.copy_from_slice(&payload[..32]);
            let pending = payload[32];
            if pending != 0 {
                for (index, data) in migrate(&dir, &master, Some(pending))? {
                    atomic_write(&dir.join(format!("{}.enc", WORKSPACES[index])), &[&data])?;
                }
            }
            (master, wrapping, salt, pending)
        };

        if pending != 0 {
            write_key(&dir, &salt, &wrapping, &master, 0)?;
        }
        Ok(Self {
            dir,
            env: env.into(),
            master: Arc::new(master),
        })
    }

    pub fn workspace(&self, env: &str) -> Result<Self> {
        ensure!(WORKSPACES.contains(&env), "Choose Sandbox or Production.");
        Ok(Self {
            dir: self.dir.clone(),
            env: env.into(),
            master: Arc::clone(&self.master),
        })
    }

    pub fn path(&self) -> PathBuf {
        self.dir.join(format!("{}.enc", self.env))
    }

    pub fn exists(&self) -> Result<bool> {
        Ok(open_file(&self.dir, &format!("{}.enc", self.env))?.is_some())
    }

    pub fn read(&self) -> Result<Value> {
        let mut data = read_file(&self.dir, &format!("{}.enc", self.env))?;
        ensure!(data.starts_with(DATA_VERSION), "Unexpected vault format.");
        let body = decrypt(
            &self.master,
            self.env.as_bytes(),
            &mut data[DATA_VERSION.len()..],
        )?;
        Ok(serde_json::from_slice(body)?)
    }

    pub fn save(&self, state: &Value) -> Result<()> {
        let mut data = Zeroizing::new(serde_json::to_vec(state)?);
        let encrypted = encrypt(&self.master, self.env.as_bytes(), &mut data)?;
        atomic_write(&self.path(), &[DATA_VERSION, &encrypted])
    }

    #[cfg(test)]
    pub fn isolated(dir: &Path) -> Self {
        Self {
            dir: dir.into(),
            env: "sandbox".into(),
            master: Arc::new(Zeroizing::new([3; 32])),
        }
    }
}

fn random_key() -> Result<Key> {
    let mut key = Key::default();
    OsRng.try_fill_bytes(&mut *key)?;
    Ok(key)
}

fn wrapping_key(passphrase: &[u8], salt: &[u8], secret: &Key) -> Result<Key> {
    // Version 1 uses the second recommended Argon2id profile in RFC 9106.
    let params = Params::new(64 * 1024, 3, 4, Some(32)).map_err(|e| anyhow!(e))?;
    let mut memory = Zeroizing::new(vec![Block::default(); params.block_count()]);
    let kdf = Argon2::new_with_secret(&**secret, Algorithm::Argon2id, Version::V0x13, params)
        .map_err(|e| anyhow!(e))?;
    let mut key = Key::default();
    kdf.hash_password_into_with_memory(passphrase, salt, &mut *key, &mut *memory)
        .map_err(|e| anyhow!(e))?;
    Ok(key)
}

// The authenticated bit mask permits legacy reads only during migration. Publish and sync
// the wrapped master first so that every atomic replacement is recoverable after a crash.
fn write_key(dir: &Path, salt: &[u8], wrapping: &Key, master: &Key, pending: u8) -> Result<()> {
    let mut payload = Zeroizing::new([0; 33]);
    payload[..32].copy_from_slice(&**master);
    payload[32] = pending;
    let encrypted = encrypt(wrapping, KEY_VERSION, &mut *payload)?;
    atomic_write(&dir.join(KEY_FILE), &[KEY_VERSION, salt, &encrypted])
}

fn migrate(dir: &Path, master: &Key, pending: Option<u8>) -> Result<Vec<(usize, Vec<u8>)>> {
    let mut changes = Vec::new();
    for (index, env) in WORKSPACES.iter().enumerate() {
        if pending.is_some_and(|mask| mask & (1 << index) == 0) {
            continue;
        }
        let Some(mut file) = open_file(dir, &format!("{env}.enc"))? else {
            ensure!(pending.is_none(), "Missing workspace during migration.");
            continue;
        };
        let mut data = Zeroizing::new(Vec::new());
        file.read_to_end(&mut data)?;
        if data.starts_with(DATA_VERSION) {
            ensure!(
                pending.is_some(),
                "Missing vault.key for a protected vault."
            );
            decrypt(master, env.as_bytes(), &mut data[DATA_VERSION.len()..])?;
            continue;
        }
        let old_key = lookup_secret(&["app", "cleardue", "environment", env])?;
        let plaintext = decrypt(&old_key, b"", &mut data)
            .context("Cannot migrate LedgerAhead. Check the original vault and desktop keyring.")?;
        let encrypted = encrypt(master, env.as_bytes(), plaintext)?;
        changes.push((index, [DATA_VERSION, &encrypted].concat()));
    }
    Ok(changes)
}

fn encrypt(key: &Key, context: &[u8], data: &mut [u8]) -> Result<Vec<u8>> {
    let nonce = rand::random::<[u8; 12]>();
    let tag = Aes256Gcm::new((&**key).into())
        .encrypt_in_place_detached(Nonce::from_slice(&nonce), context, data)
        .map_err(|_| anyhow!("Could not encrypt the vault."))?;
    Ok([nonce.as_slice(), &tag, data].concat())
}

fn decrypt<'a>(key: &Key, context: &[u8], data: &'a mut [u8]) -> Result<&'a mut [u8]> {
    ensure!(data.len() >= HEADER_LEN, "Incomplete LedgerAhead vault.");
    let (header, body) = data.split_at_mut(HEADER_LEN);
    Aes256Gcm::new((&**key).into())
        .decrypt_in_place_detached(
            Nonce::from_slice(&header[..12]),
            context,
            body,
            Tag::from_slice(&header[12..]),
        )
        .map_err(|_| anyhow!("Could not authenticate the LedgerAhead vault."))?;
    Ok(body)
}

fn secret_tool() -> Command {
    let mut command = Command::new("/usr/bin/secret-tool");
    command.env_clear().stderr(Stdio::null());
    for name in [
        "HOME",
        "XDG_RUNTIME_DIR",
        "DBUS_SESSION_BUS_ADDRESS",
        "DISPLAY",
        "WAYLAND_DISPLAY",
        "XAUTHORITY",
    ] {
        if let Some(value) = std::env::var_os(name) {
            command.env(name, value);
        }
    }
    command
}

fn lookup_secret(attrs: &[&str]) -> Result<Key> {
    let output = secret_tool()
        .arg("lookup")
        .args(attrs)
        .output()
        .context("Install libsecret to use the desktop keyring.")?;
    let bytes = Zeroizing::new(output.stdout);
    ensure!(
        output.status.success(),
        "Unlock the desktop keyring and check the LedgerAhead key."
    );
    let mut key = Key::default();
    hex::decode_to_slice(bytes.trim_ascii(), &mut *key)
        .map_err(|_| anyhow!("Invalid LedgerAhead keyring entry."))?;
    Ok(key)
}

fn store_secret(attrs: &[&str], secret: &Key) -> Result<()> {
    let mut child = secret_tool()
        .args(["store", "--label", "LedgerAhead"])
        .args(attrs)
        .stdin(Stdio::piped())
        .spawn()?;
    let mut encoded = Zeroizing::new([0; 64]);
    hex::encode_to_slice(secret.as_slice(), &mut *encoded)?;
    let written = child
        .stdin
        .take()
        .context("Keyring input unavailable.")?
        .write_all(&*encoded);
    let status = child.wait()?;
    written?;
    ensure!(
        status.success(),
        "Unlock the desktop keyring to set up LedgerAhead."
    );
    Ok(())
}

// Resolve every component relative to the previous directory descriptor. This keeps both
// reads and atomic renames inside the checked directory even if a path component changes.
fn private_directory(dir: &Path) -> Result<File> {
    ensure!(
        dir.is_absolute() && dir.file_name().is_some(),
        "Invalid vault directory."
    );
    let flags = OFlags::RDONLY | OFlags::CLOEXEC | OFlags::DIRECTORY | OFlags::NOFOLLOW;
    let mut current = fs::open("/", flags, Mode::empty())?;
    for component in dir.components() {
        if component == Component::RootDir {
            continue;
        }
        let Component::Normal(name) = component else {
            anyhow::bail!("Invalid vault directory.");
        };
        current = match fs::openat(&current, name, flags, Mode::empty()) {
            Err(Errno::NOENT) => {
                fs::mkdirat(&current, name, Mode::RWXU)?;
                fs::openat(&current, name, flags, Mode::empty())?
            }
            result => result?,
        };
    }
    let file = File::from(current);
    let metadata = file.metadata()?;
    ensure!(
        metadata.uid() == process::geteuid().as_raw(),
        "Wrong owner for the vault directory."
    );
    if metadata.mode() & 0o7777 != 0o700 {
        fs::fchmod(&file, Mode::RWXU)?;
    }
    Ok(file)
}

fn open_file(dir: &Path, name: &str) -> Result<Option<File>> {
    let directory = private_directory(dir)?;
    let flags = OFlags::RDONLY | OFlags::CLOEXEC | OFlags::NOFOLLOW | OFlags::NONBLOCK;
    let file = match fs::openat(directory, name, flags, Mode::empty()) {
        Err(Errno::NOENT) => return Ok(None),
        result => File::from(result?),
    };
    let metadata = file.metadata()?;
    ensure!(
        metadata.is_file()
            && metadata.uid() == process::geteuid().as_raw()
            && metadata.nlink() == 1,
        "Unsafe LedgerAhead file."
    );
    if metadata.mode() & 0o7777 != 0o600 {
        fs::fchmod(&file, Mode::RUSR | Mode::WUSR)?;
    }
    Ok(Some(file))
}

fn read_file(dir: &Path, name: &str) -> Result<Zeroizing<Vec<u8>>> {
    let mut data = Zeroizing::new(Vec::new());
    open_file(dir, name)?
        .context("Missing LedgerAhead file.")?
        .read_to_end(&mut data)?;
    Ok(data)
}

pub fn atomic_write(path: &Path, parts: &[&[u8]]) -> Result<()> {
    let dir = path.parent().context("Missing vault directory.")?;
    let name = path
        .file_name()
        .and_then(|s| s.to_str())
        .context("Invalid vault filename.")?;
    let directory = private_directory(dir)?;
    open_file(dir, name)?;
    let temp = format!(".ledgerahead-{}", uuid::Uuid::new_v4());
    let mut file = File::from(fs::openat(
        &directory,
        &temp,
        OFlags::WRONLY | OFlags::CREATE | OFlags::EXCL | OFlags::CLOEXEC,
        Mode::RUSR | Mode::WUSR,
    )?);
    let result = (|| -> Result<()> {
        for part in parts {
            file.write_all(part)?;
        }
        file.sync_all()?;
        fs::renameat(&directory, &temp, &directory, name)?;
        Ok(())
    })();
    if result.is_err() {
        let _ = fs::unlinkat(&directory, &temp, AtFlags::empty());
    }
    result?;
    directory.sync_all()?;
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::backend::Backend;
    use crate::credentials::Change;
    use serde_json::json;
    use std::fs;
    use std::os::unix::fs::symlink;

    const PASS: &[u8] = b"a test phrase only";

    #[test]
    fn authenticated_roundtrip_and_tamper_rejection() -> Result<()> {
        let dir = tempfile::tempdir()?;
        let vault = Vault::isolated(dir.path());
        let original = json!({"secret":"private test credential"});
        vault.save(&original)?;
        let mut bytes = fs::read(vault.path())?;
        assert!(!String::from_utf8_lossy(&bytes).contains("credential"));
        assert_eq!(vault.read()?, original);
        assert_eq!(fs::metadata(dir.path())?.mode() & 0o777, 0o700);
        assert_eq!(fs::metadata(vault.path())?.mode() & 0o777, 0o600);
        let other = vault.workspace("production")?;
        fs::write(other.path(), &bytes)?;
        assert!(other.read().is_err(), "Workspace substitution must fail.");
        bytes[DATA_VERSION.len() + HEADER_LEN] ^= 1;
        fs::write(vault.path(), bytes)?;
        assert!(vault.read().is_err());
        Ok(())
    }

    #[test]
    fn protected_file_with_missing_key_is_never_reinitialized() -> Result<()> {
        let dir = tempfile::tempdir()?;
        let vault = Vault::isolated(dir.path()).workspace("production")?;
        vault.save(&json!({"cards":[]}))?;
        assert!(Vault::needs_setup(dir.path()).is_err());
        assert!(Vault::unlock(dir.path().into(), "sandbox", PASS, true).is_err());
        assert_eq!(vault.read()?, json!({"cards":[]}));
        Ok(())
    }

    #[test]
    fn rejects_symlinks_and_unsafe_workspace_names() -> Result<()> {
        let parent = tempfile::tempdir()?;
        let target = parent.path().join("target");
        let link = parent.path().join("link");
        fs::create_dir(&target)?;
        symlink(&target, &link)?;
        assert!(Vault::needs_setup(&link).is_err());
        assert!(Vault::needs_setup(&link.join("child")).is_err());
        let vault = Vault::isolated(&target);
        assert!(vault.workspace("../other").is_err());
        symlink(target.join("missing"), vault.path())?;
        assert!(vault.exists().is_err());
        assert!(vault.save(&json!({})).is_err());
        symlink(vault.path(), target.join("environment"))?;
        assert!(Vault::selected_environment(&target).is_err());
        symlink(vault.path(), target.join(KEY_FILE))?;
        assert!(Vault::needs_setup(&target).is_err());
        Ok(())
    }

    #[test]
    fn setup_rejects_short_or_padded_passphrases() -> Result<()> {
        let dir = tempfile::tempdir()?;
        for pass in ["é".repeat(13), " ".repeat(14), "a".repeat(1025)] {
            assert!(Vault::unlock(dir.path().into(), "sandbox", pass.as_bytes(), true).is_err());
        }
        assert!(Vault::needs_setup(dir.path())?);
        Ok(())
    }

    #[test]
    #[ignore = "run via tests/keyring.sh in an isolated Secret Service session"]
    fn isolated_keyring_roundtrip() -> Result<()> {
        assert_eq!(
            std::env::var("LEDGERAHEAD_TEST_BUS")?,
            std::env::var("DBUS_SESSION_BUS_ADDRESS")?
        );
        let temp = tempfile::tempdir()?;
        let dir = temp.path();
        let mut app = Backend::unlock(dir.into(), PASS, true)?;
        assert!(!Vault::needs_setup(dir)?);
        assert!(Backend::unlock(dir.into(), PASS, true).is_err());
        assert!(Backend::unlock(dir.into(), b"a different phrase", false).is_err());
        for env in WORKSPACES {
            let response = app.configure(Change::Save {
                env: env.into(),
                client_id: Zeroizing::new("test".into()),
                secret: Zeroizing::new("not-a-real-token".into()),
            })?;
            assert_eq!(response["ready"], true);
            assert!(!response.to_string().contains("not-a-real-token"));
            let mut reopened = Backend::unlock(dir.into(), PASS, false)?;
            assert_eq!(reopened.handle(&json!({"action":"get"}))?, response);
        }
        let mut key = fs::read(dir.join(KEY_FILE))?;
        let salt = &key[KEY_VERSION.len()..KEY_VERSION.len() + SALT_LEN];
        let attrs = ["app", "cleardue", "installation", &hex::encode(salt)];
        let secret = lookup_secret(&attrs)?;
        for env in WORKSPACES {
            let mut ciphertext = fs::read(dir.join(format!("{env}.enc")))?;
            assert!(
                decrypt(
                    &secret,
                    env.as_bytes(),
                    &mut ciphertext[DATA_VERSION.len()..]
                )
                .is_err()
            );
        }
        store_secret(&attrs, &random_key()?)?;
        assert!(Backend::unlock(dir.into(), PASS, false).is_err());
        store_secret(&attrs, &secret)?;
        key[KEY_VERSION.len() + SALT_LEN] ^= 1;
        fs::write(dir.join(KEY_FILE), key)?;
        assert!(Backend::unlock(dir.into(), PASS, false).is_err());

        legacy_migration()
    }

    fn legacy_migration() -> Result<()> {
        let temp = tempfile::tempdir()?;
        let dir = temp.path();
        let keys = [random_key()?, random_key()?];
        let mut originals = Vec::new();
        for (index, env) in WORKSPACES.iter().enumerate() {
            let attrs = ["app", "cleardue", "environment", env];
            ensure!(
                lookup_secret(&attrs).is_err(),
                "Expected an empty test keyring."
            );
            store_secret(&attrs, &keys[index])?;
            let mut bytes = serde_json::to_vec(&json!({"secret":env}))?;
            let data = encrypt(&keys[index], b"", &mut bytes)?;
            fs::write(dir.join(format!("{env}.enc")), &data)?;
            originals.push(data);
        }

        // Bad second file must leave the good first file and both keyring entries intact.
        fs::write(dir.join("production.enc"), [0; 64])?;
        assert!(Vault::unlock(dir.into(), "sandbox", PASS, true).is_err());
        assert!(!dir.join(KEY_FILE).exists());
        assert_eq!(fs::read(dir.join("sandbox.enc"))?, originals[0]);
        fs::write(dir.join("production.enc"), &originals[1])?;
        let migrated = Vault::unlock(dir.into(), "sandbox", PASS, true)?;
        for (index, env) in WORKSPACES.iter().enumerate() {
            let vault = migrated.workspace(env)?;
            assert_eq!(vault.read()?, json!({"secret":env}));
            assert_ne!(fs::read(vault.path())?, originals[index]);
            assert!(lookup_secret(&["app", "cleardue", "environment", env])? == keys[index]);
        }

        // Recreate an interrupted migration after the first replacement, then resume.
        let data = fs::read(dir.join(KEY_FILE))?;
        let salt = &data[KEY_VERSION.len()..KEY_VERSION.len() + SALT_LEN];
        let secret = lookup_secret(&["app", "cleardue", "installation", &hex::encode(salt)])?;
        let wrapping = wrapping_key(PASS, salt, &secret)?;
        write_key(dir, salt, &wrapping, &migrated.master, 3)?;
        fs::write(dir.join("production.enc"), &originals[1])?;
        let reopened = Vault::unlock(dir.into(), "production", PASS, false)?;
        assert_eq!(reopened.read()?, json!({"secret":"production"}));
        assert_eq!(
            reopened.workspace("sandbox")?.read()?,
            json!({"secret":"sandbox"})
        );
        fs::write(dir.join("production.enc"), &originals[1])?;
        assert!(
            Vault::unlock(dir.into(), "production", PASS, false)?
                .read()
                .is_err()
        );
        Ok(())
    }
}
