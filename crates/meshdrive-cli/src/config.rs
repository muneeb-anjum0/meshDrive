//! Versioned settings and separate, origin-bound credentials.
use super::{Args, Command, Key, Setting};
use meshdrive_client::{Config, Error, Result, endpoint};
use meshdrive_core::SecretString;
use meshdrive_protocol::tls::private_file;
use serde::{Deserialize, Serialize};
use serde_json::{Value, json};
use std::{
    collections::BTreeMap,
    env,
    fs::{self, File},
    io::{IsTerminal, Read, Write},
    os::unix::fs::{DirBuilderExt, MetadataExt, OpenOptionsExt},
    path::{Path, PathBuf},
};
use zeroize::Zeroizing;

#[derive(Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
struct Settings {
    version: u32,
    profiles: BTreeMap<String, Profile>,
}
#[derive(Clone, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Profile {
    pub endpoint: String,
    pub ca_cert: PathBuf,
    pub timeout: u64,
}
impl Profile {
    fn validate(&self) -> Result<()> {
        endpoint(&self.endpoint)?;
        if !(1..=3600).contains(&self.timeout)
            || !self.ca_cert.is_absolute()
            || self.ca_cert.to_str().is_none()
        {
            return Err(Error::Invalid);
        }
        Ok(())
    }
    pub fn transport<'a>(&'a self, ca: &'a [u8]) -> Config<'a> {
        Config {
            origin: &self.endpoint,
            ca,
            timeout: self.timeout,
        }
    }
    pub fn ca(&self) -> Result<Vec<u8>> {
        self.validate()?;
        let flags = rustix::fs::OFlags::NOFOLLOW | rustix::fs::OFlags::NONBLOCK;
        let file = fs::OpenOptions::new()
            .read(true)
            .custom_flags(flags.bits() as i32)
            .open(&self.ca_cert)?;
        if !file.metadata()?.is_file() {
            return Err(Error::Local);
        }
        let mut data = Vec::new();
        file.take(65537).read_to_end(&mut data)?;
        if data.len() > 65536 {
            return Err(Error::Invalid);
        }
        self.transport(&data).validate()?;
        Ok(data)
    }
}
fn check_name(name: &str) -> Result<()> {
    if name.is_empty()
        || name.len() > 64
        || !name
            .bytes()
            .all(|b| b.is_ascii_alphanumeric() || matches!(b, b'-' | b'_'))
    {
        return Err(Error::Invalid);
    }
    Ok(())
}
fn ancestors(path: &Path) -> Result<()> {
    for p in path
        .ancestors()
        .skip(1)
        .filter(|p| !p.as_os_str().is_empty())
    {
        if p.try_exists()? && !p.symlink_metadata()?.is_dir() {
            return Err(Error::Local);
        }
    }
    Ok(())
}
fn atomic(path: &Path, data: &[u8], replace: bool) -> Result<()> {
    let parent = path.parent().ok_or(Error::Invalid)?;
    let mut temp = tempfile::Builder::new()
        .prefix(".meshdrive-secret-")
        .tempfile_in(parent)?;
    temp.write_all(data)?;
    temp.as_file().sync_all()?;
    if replace {
        temp.persist(path)
    } else {
        temp.persist_noclobber(path)
    }
    .map_err(|_| Error::Local)?;
    File::open(parent)?.sync_all().map_err(|_| Error::Sync)
}
fn variable(key: &str) -> Result<Option<String>> {
    env::var_os(key)
        .map(|v| v.into_string().map_err(|_| Error::Invalid))
        .transpose()
}
pub struct Store {
    pub profile: Profile,
    pub name: String,
    credential: PathBuf,
    _lock: Option<File>,
}
impl Store {
    pub fn open(args: &Args) -> Result<Self> {
        let init = matches!(args.command, Command::Init);
        let setting = match &args.command {
            Command::Config(Setting::Set { key, value }) => Some((key, value)),
            _ => None,
        };
        let edit = init
            || setting.is_some()
            || matches!(args.command, Command::Login { .. } | Command::Logout);
        let name = args
            .profile
            .clone()
            .or(variable("MESHDRIVE_PROFILE")?)
            .unwrap_or_else(|| "default".into());
        check_name(&name)?;
        let path = match args
            .config
            .clone()
            .or_else(|| env::var_os("MESHDRIVE_CONFIG").map(PathBuf::from))
        {
            Some(path) => std::path::absolute(path)?,
            None => {
                let base = env::var_os("XDG_CONFIG_HOME")
                    .map(PathBuf::from)
                    .or_else(|| env::var_os("HOME").map(|h| PathBuf::from(h).join(".config")))
                    .ok_or(Error::Invalid)?;
                if !base.is_absolute() {
                    return Err(Error::Invalid);
                }
                base.join("meshdrive/config.toml")
            }
        };
        let parent = path.parent().ok_or(Error::Invalid)?;
        if path.to_str().is_none() {
            return Err(Error::Invalid);
        }
        ancestors(&path)?;
        if init {
            fs::DirBuilder::new()
                .recursive(true)
                .mode(0o700)
                .create(parent)?
        }
        let dir = File::open(parent)?;
        let m = dir.metadata()?;
        if !m.is_dir() || m.mode() & 0o077 != 0 || m.uid() != rustix::process::geteuid().as_raw() {
            return Err(Error::Local);
        }
        if edit {
            dir.try_lock().map_err(|_| Error::Local)?
        }
        let exists = path.try_exists()?;
        let mut cfg = if init && !exists {
            Settings {
                version: 1,
                profiles: BTreeMap::new(),
            }
        } else {
            let raw = private_file(&path, 131072)?;
            toml::from_str::<Settings>(std::str::from_utf8(&raw).map_err(|_| Error::Invalid)?)
                .map_err(|_| Error::Invalid)?
        };
        if cfg.version != 1 || cfg.profiles.is_empty() && !init {
            return Err(Error::Invalid);
        }
        for (k, v) in &cfg.profiles {
            check_name(k)?;
            v.validate()?
        }
        let mut profile = if init {
            if cfg.profiles.contains_key(&name) {
                return Err(Error::Exists);
            }
            Profile {
                endpoint: String::new(),
                ca_cert: PathBuf::new(),
                timeout: 60,
            }
        } else {
            cfg.profiles.get(&name).ok_or(Error::Invalid)?.clone()
        };
        let credential = parent.join(format!(
            ".meshdrive-{}-{name}.credential",
            blake3::hash(path.file_name().ok_or(Error::Invalid)?.as_encoded_bytes())
        ));
        let mut store = Self {
            profile: profile.clone(),
            name: name.clone(),
            credential,
            _lock: edit.then_some(dir),
        };
        if let Some((key, value)) = setting {
            match key {
                Key::Endpoint => profile.endpoint = value.clone(),
                Key::CaCert => profile.ca_cert = std::path::absolute(value)?,
                Key::Timeout => profile.timeout = value.parse().map_err(|_| Error::Invalid)?,
            }
        } else if !matches!(args.command, Command::Logout) {
            if let Some(origin) = args.endpoint.clone().or(variable("MESHDRIVE_ENDPOINT")?) {
                profile.endpoint = origin
            }
            if let Some(ca) = args
                .ca_cert
                .clone()
                .or_else(|| env::var_os("MESHDRIVE_CA_CERT").map(PathBuf::from))
            {
                profile.ca_cert = std::path::absolute(ca)?
            }
            if let Some(t) = args.timeout {
                profile.timeout = t
            } else if let Some(t) = variable("MESHDRIVE_TIMEOUT")? {
                profile.timeout = t.parse().map_err(|_| Error::Invalid)?
            }
        }
        profile.validate()?;
        if init || setting.is_some() {
            profile.ca()?;
            cfg.profiles.insert(name, profile.clone());
            let data = toml::to_string(&cfg).map_err(|_| Error::Invalid)?;
            if data.len() > 131072 {
                return Err(Error::Invalid);
            }
            atomic(&path, data.as_bytes(), exists)?;
        }
        store.profile = profile;
        Ok(store)
    }
    pub fn show(&self, setting: Option<&Setting>) -> Result<Value> {
        let p = &self.profile;
        Ok(match setting {
            Some(Setting::Get { key }) => match key {
                Key::Endpoint => json!(p.endpoint),
                Key::CaCert => json!(p.ca_cert),
                Key::Timeout => json!(p.timeout),
            },
            Some(Setting::Validate) => {
                p.ca()?;
                json!({"profile":self.name,"valid":true})
            }
            _ => json!({"version":1,"profile":self.name,"settings":p}),
        })
    }
    fn prefix(&self, ca: &[u8]) -> String {
        format!(
            "meshdrive-v1 {} {}\n",
            blake3::hash(self.profile.endpoint.as_bytes()),
            blake3::hash(ca)
        )
    }
    fn stored(&self) -> Result<Zeroizing<Vec<u8>>> {
        let data = private_file(&self.credential, 4352)?;
        if !data.starts_with(b"meshdrive-v1 ") {
            return Err(Error::Local);
        }
        Ok(data)
    }
    pub fn load(&self, ca: &[u8]) -> Result<SecretString> {
        if !self.credential.try_exists()? {
            return Err(Error::Missing);
        }
        let raw = self.stored()?;
        token(
            raw.strip_prefix(self.prefix(ca).as_bytes())
                .ok_or(Error::Missing)?,
        )
    }
    pub fn save(&self, ca: &[u8], secret: &SecretString) -> Result<()> {
        let exists = self.credential.try_exists()?;
        if exists {
            self.stored()?;
        }
        let mut data = Zeroizing::new(self.prefix(ca));
        data.push_str(secret.expose_secret());
        atomic(&self.credential, data.as_bytes(), exists)
    }
    pub fn logout(&self) -> Result<Value> {
        self.stored()?;
        fs::remove_file(&self.credential)?;
        File::open(self.credential.parent().ok_or(Error::Local)?)?.sync_all()?;
        Ok(
            json!({"profile":self.name,"local_credential_removed":true,"server_token_revoked":false}),
        )
    }
}
fn token(bytes: &[u8]) -> Result<SecretString> {
    if bytes.len() > 4096 {
        return Err(Error::Invalid);
    }
    let raw = std::str::from_utf8(bytes)
        .map_err(|_| Error::Invalid)?
        .trim();
    if raw.is_empty() || !raw.bytes().all(|b| b.is_ascii_graphic()) {
        return Err(Error::Invalid);
    }
    Ok(SecretString::new(raw))
}
pub fn input(stdin: bool, path: Option<&Path>) -> Result<SecretString> {
    if let Some(path) = path {
        ancestors(path)?;
        return token(&private_file(path, 4096)?);
    }
    let terminal = std::io::stdin().is_terminal();
    if stdin && !terminal {
        let mut data = Zeroizing::new(Vec::new());
        std::io::stdin().take(4097).read_to_end(&mut data)?;
        token(&data)
    } else if !stdin && terminal {
        let data = Zeroizing::new(rpassword::prompt_password("Administrator credential: ")?);
        token(data.as_bytes())
    } else {
        Err(Error::Invalid)
    }
}
