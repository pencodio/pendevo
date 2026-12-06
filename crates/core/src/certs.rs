//! Local HTTPS (roadmap milestone 12): the PenDevo root CA and one certificate per project.
//!
//! Each data folder has its own CA. Its certificate is `<data>\certs\ca.pem` and its key is
//! kept encrypted with DPAPI in `<data>\certs\ca.json`, so only this Windows account can sign
//! with it. Project certificates and their keys are in `<data>\proxy\certs`, where the Web proxy
//! reads them; each has a small JSON file that says which names it holds and when it ends, so
//! PenDevo knows when to make it again.

use std::path::{Path, PathBuf};

use rcgen::{
    BasicConstraints, CertificateParams, DistinguishedName, DnType, ExtendedKeyUsagePurpose, IsCa,
    Issuer, KeyPair, KeyUsagePurpose, SerialNumber,
};
use serde::{Deserialize, Serialize};
use time::{Duration, OffsetDateTime};

use crate::databases::secret::Secret;
use crate::paths::Paths;

/// How long the CA is valid.
const CA_DAYS: i64 = 3650;

/// How long a project certificate is valid.
const PROJECT_DAYS: i64 = 730;

/// A project certificate with fewer days left than this is made again.
pub const RENEW_DAYS: i64 = 30;

/// Settings warns when the CA has fewer days left than this, so it is renewed in time.
pub const CA_WARNING_DAYS: i64 = 90;

/// File name of the certificate the Web proxy's default server uses (for `https://localhost`
/// and unknown names). Project names cannot start with `_`, so it never clashes.
pub const DEFAULT_CERT: &str = "_default";

/// Common name of the CA, as Windows shows it in the certificate store.
pub const CA_NAME: &str = "PenDevo Local CA";

/// Why a certificate could not be made, saved or read.
#[derive(Debug, thiserror::Error)]
pub enum CertError {
    #[error("could not make the certificate: {0}")]
    Make(#[from] rcgen::Error),
    #[error("could not read or write {path}: {source}")]
    File {
        path: PathBuf,
        source: std::io::Error,
    },
    #[error("{0} is damaged")]
    Damaged(PathBuf),
    #[error("could not read the CA key with this Windows account: {0}")]
    Key(std::io::Error),
    #[error("the Windows certificate store refused: {0}")]
    Store(std::io::Error),
    #[error("Windows did not get permission to change the trusted certificates")]
    Cancelled,
}

/// Where the PenDevo CA stands, for Settings.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Serialize, Deserialize)]
pub enum TrustState {
    /// No CA was made yet.
    #[default]
    None,
    /// The CA exists but Windows does not trust it (the user said No, or removed it).
    Made,
    /// The CA is in the current user's trusted root store.
    Trusted,
}

/// What `ca.json` holds next to `ca.pem`.
#[derive(Debug, Clone, Serialize, Deserialize)]
struct AuthorityFile {
    /// A random id, also the CA's organisational unit, so two data folders have two CAs.
    id: String,
    /// End of validity, Unix seconds.
    not_after: i64,
    /// The private key in PEM, encrypted with DPAPI.
    key: Secret,
}

/// The PenDevo root CA, ready to sign project certificates.
pub struct Authority {
    id: String,
    cert_pem: String,
    not_after: OffsetDateTime,
    key: KeyPair,
}

impl std::fmt::Debug for Authority {
    fn fmt(&self, formatter: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        formatter
            .debug_struct("Authority")
            .field("id", &self.id)
            .field("not_after", &self.not_after)
            .finish_non_exhaustive()
    }
}

impl Authority {
    /// Makes a new CA, valid from a day before `now` for ten years.
    ///
    /// * `now` - the current time.
    ///
    /// Returns the CA, or an error when the key or certificate cannot be made.
    pub fn create(now: OffsetDateTime) -> Result<Authority, CertError> {
        let id = random_hex(8)?;
        let key = KeyPair::generate()?;
        let mut params = authority_params(&id);
        params.not_before = now - Duration::days(1);
        params.not_after = now + Duration::days(CA_DAYS);
        params.serial_number = Some(random_serial()?);
        let cert = params.self_signed(&key)?;
        Ok(Authority {
            id,
            cert_pem: cert.pem(),
            not_after: params.not_after,
            key,
        })
    }

    /// Returns the random id that tells this CA apart from the CA of another data folder.
    pub fn id(&self) -> &str {
        &self.id
    }

    /// Returns the CA certificate in PEM, for the Windows store and the trust bundles.
    pub fn cert_pem(&self) -> &str {
        &self.cert_pem
    }

    /// Returns the CA certificate in DER, as the Windows store holds it.
    pub fn cert_der(&self) -> Result<Vec<u8>, CertError> {
        match pem::parse(&self.cert_pem) {
            Ok(parsed) => Ok(parsed.into_contents()),
            Err(_) => Err(CertError::Damaged(PathBuf::from("ca.pem"))),
        }
    }

    /// Returns the end of the CA's validity.
    pub fn not_after(&self) -> OffsetDateTime {
        self.not_after
    }

    /// Makes a certificate for a project's names, signed by this CA.
    ///
    /// * `names` - the DNS names, the first one is also the common name.
    /// * `now` - the current time.
    ///
    /// Returns the certificate, its key and its info, or an error when a name is not valid.
    pub fn issue(
        &self,
        names: &[String],
        now: OffsetDateTime,
    ) -> Result<ProjectCertificate, CertError> {
        let key = KeyPair::generate()?;
        let mut params = CertificateParams::new(names.to_vec())?;
        let mut subject = DistinguishedName::new();
        if let Some(first) = names.first() {
            subject.push(DnType::CommonName, first.as_str());
        }
        subject.push(DnType::OrganizationName, "PenDevo");
        params.distinguished_name = subject;
        params.is_ca = IsCa::ExplicitNoCa;
        params.key_usages = vec![KeyUsagePurpose::DigitalSignature];
        params.extended_key_usages = vec![ExtendedKeyUsagePurpose::ServerAuth];
        params.use_authority_key_identifier_extension = true;
        params.not_before = now - Duration::days(1);
        params.not_after = now + Duration::days(PROJECT_DAYS);
        params.serial_number = Some(random_serial()?);
        let issuer = Issuer::new(authority_params(&self.id), &self.key);
        let cert = params.signed_by(&key, &issuer)?;
        Ok(ProjectCertificate {
            cert_pem: cert.pem(),
            key_pem: key.serialize_pem(),
            info: CertificateInfo {
                ca: self.id.clone(),
                names: names.to_vec(),
                not_after: params.not_after.unix_timestamp(),
            },
        })
    }
}

/// The subject, key identifier and usages of the CA. The same values rebuild the issuer from a
/// saved key, so no certificate parser is needed.
///
/// * `id` - the CA's random id.
fn authority_params(id: &str) -> CertificateParams {
    let mut params = CertificateParams::default();
    let mut subject = DistinguishedName::new();
    subject.push(DnType::CommonName, CA_NAME);
    subject.push(DnType::OrganizationName, "PenDevo");
    subject.push(DnType::OrganizationalUnitName, id);
    params.distinguished_name = subject;
    params.is_ca = IsCa::Ca(BasicConstraints::Constrained(0));
    params.key_usages = vec![
        KeyUsagePurpose::KeyCertSign,
        KeyUsagePurpose::CrlSign,
        KeyUsagePurpose::DigitalSignature,
    ];
    params
}

/// A project certificate: what the Web proxy reads and what tells PenDevo when to renew it.
#[derive(Debug, Clone)]
pub struct ProjectCertificate {
    /// The certificate in PEM.
    pub cert_pem: String,
    /// Its private key in PEM; Nginx reads it, so it is not encrypted.
    pub key_pem: String,
    /// The names and end date.
    pub info: CertificateInfo,
}

/// What a project certificate holds, saved as `<project>.json` next to it.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct CertificateInfo {
    /// The id of the CA that signed it.
    pub ca: String,
    /// The DNS names in it.
    pub names: Vec<String>,
    /// End of validity, Unix seconds.
    pub not_after: i64,
}

impl CertificateInfo {
    /// Tells whether the certificate must be made again: another CA, other names (order does
    /// not matter), or fewer than [`RENEW_DAYS`] days left.
    ///
    /// * `authority` - the current CA.
    /// * `names` - the names the project has now.
    /// * `now` - the current time.
    ///
    /// Returns true when a new certificate is needed.
    pub fn needs_new(&self, authority: &Authority, names: &[String], now: OffsetDateTime) -> bool {
        if self.ca != authority.id {
            return true;
        }
        let mut wanted = names.to_vec();
        wanted.sort();
        wanted.dedup();
        let mut held = self.names.clone();
        held.sort();
        held.dedup();
        if wanted != held {
            return true;
        }
        let renew_from = now + Duration::days(RENEW_DAYS);
        self.not_after < renew_from.unix_timestamp()
    }
}

/// Returns `<data>\certs\ca.pem`, the CA certificate.
///
/// * `paths` - the PenDevo folders.
pub fn authority_cert_path(paths: &Paths) -> PathBuf {
    paths.certs().join("ca.pem")
}

/// Returns `<data>\certs\ca.json`, the CA id, end date and encrypted key.
///
/// * `paths` - the PenDevo folders.
fn authority_file_path(paths: &Paths) -> PathBuf {
    paths.certs().join("ca.json")
}

/// The files of one project certificate.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ProjectCertFiles {
    /// `<project>.pem`, the certificate.
    pub cert: PathBuf,
    /// `<project>.key`, the private key.
    pub key: PathBuf,
    /// `<project>.json`, its [`CertificateInfo`].
    pub info: PathBuf,
}

/// Returns the files of a project's certificate in `<data>\proxy\certs`.
///
/// * `paths` - the PenDevo folders.
/// * `project` - the project name.
pub fn project_cert_files(paths: &Paths, project: &str) -> ProjectCertFiles {
    cert_files_in(&paths.proxy_certs(), project)
}

/// Returns the files of a certificate in a given folder.
///
/// * `folder` - the certificate folder, `<data>\proxy\certs`.
/// * `name` - the project name or [`DEFAULT_CERT`].
pub fn cert_files_in(folder: &Path, name: &str) -> ProjectCertFiles {
    let project = name;
    ProjectCertFiles {
        cert: folder.join(format!("{project}.pem")),
        key: folder.join(format!("{project}.key")),
        info: folder.join(format!("{project}.json")),
    }
}

/// Returns the name a file gets while a renewed CA waits to replace the current one:
/// `ca.pem.new`, `ca.json.new`.
///
/// * `path` - the file of the current CA.
fn staged_path(path: &Path) -> PathBuf {
    let mut name = path.as_os_str().to_owned();
    name.push(".new");
    PathBuf::from(name)
}

/// Makes the CA saved with [`Authority::stage`] the current one (Renew, once Windows trusts it).
///
/// * `paths` - the PenDevo folders.
///
/// Returns an error when a file cannot be moved.
pub fn promote_staged_authority(paths: &Paths) -> Result<(), CertError> {
    for path in [authority_cert_path(paths), authority_file_path(paths)] {
        let staged = staged_path(&path);
        std::fs::rename(&staged, &path).map_err(|source| CertError::File {
            path: staged.clone(),
            source,
        })?;
    }
    Ok(())
}

/// Deletes a CA saved with [`Authority::stage`] (Renew did not finish). Missing files are not
/// an error.
///
/// * `paths` - the PenDevo folders.
///
/// Returns an error when a file exists but cannot be removed.
pub fn discard_staged_authority(paths: &Paths) -> Result<(), CertError> {
    remove_file(&staged_path(&authority_cert_path(paths)))?;
    remove_file(&staged_path(&authority_file_path(paths)))
}

/// Returns a date as "6 Dec 2036" (UTC), as Settings and the Renew toast show the CA's last
/// day.
///
/// * `unix_seconds` - the time, Unix seconds.
pub fn day_text(unix_seconds: i64) -> String {
    const MONTHS: [&str; 12] = [
        "Jan", "Feb", "Mar", "Apr", "May", "Jun", "Jul", "Aug", "Sep", "Oct", "Nov", "Dec",
    ];
    let Ok(at) = OffsetDateTime::from_unix_timestamp(unix_seconds) else {
        return String::new();
    };
    let month = MONTHS[usize::from(u8::from(at.month())) - 1];
    format!("{} {month} {}", at.day(), at.year())
}

/// Returns how many whole days are left until a time.
///
/// * `not_after` - the end, Unix seconds.
/// * `now` - the time now, Unix seconds.
///
/// Returns the days, negative once the end has passed.
pub fn days_left(not_after: i64, now: i64) -> i64 {
    (not_after - now).div_euclid(24 * 60 * 60)
}

#[cfg(windows)]
impl Authority {
    /// Saves the CA: `ca.pem` and `ca.json` with the key encrypted for this Windows account.
    ///
    /// * `paths` - the PenDevo folders.
    ///
    /// Returns an error when a file cannot be written or the key cannot be encrypted.
    pub fn save(&self, paths: &Paths) -> Result<(), CertError> {
        self.save_to(&authority_cert_path(paths), &authority_file_path(paths))
    }

    /// Saves the CA next to the current one as `ca.pem.new` and `ca.json.new` (Renew). The
    /// current CA stays in use until [`promote_staged_authority`].
    ///
    /// * `paths` - the PenDevo folders.
    ///
    /// Returns an error when a file cannot be written or the key cannot be encrypted.
    pub fn stage(&self, paths: &Paths) -> Result<(), CertError> {
        self.save_to(
            &staged_path(&authority_cert_path(paths)),
            &staged_path(&authority_file_path(paths)),
        )
    }

    /// Writes the CA certificate and its info file.
    ///
    /// * `cert_path` - where the certificate goes.
    /// * `info_path` - where the id, end date and encrypted key go.
    fn save_to(&self, cert_path: &Path, info_path: &Path) -> Result<(), CertError> {
        let key = Secret::protect(&self.key.serialize_pem()).map_err(CertError::Key)?;
        let file = AuthorityFile {
            id: self.id.clone(),
            not_after: self.not_after.unix_timestamp(),
            key,
        };
        let text = serde_json::to_string_pretty(&file)
            .map_err(|_| CertError::Damaged(info_path.to_path_buf()))?;
        write_file(cert_path, &self.cert_pem)?;
        write_file(info_path, &text)
    }

    /// Reads the saved CA.
    ///
    /// * `paths` - the PenDevo folders.
    ///
    /// Returns the CA, `None` when none was made, or an error when a file is damaged or the
    /// key was encrypted by another Windows account.
    pub fn load(paths: &Paths) -> Result<Option<Authority>, CertError> {
        let info_path = authority_file_path(paths);
        let cert_path = authority_cert_path(paths);
        if !info_path.exists() && !cert_path.exists() {
            return Ok(None);
        }
        let text = read_file(&info_path)?;
        let Ok(file) = serde_json::from_str::<AuthorityFile>(&text) else {
            return Err(CertError::Damaged(info_path));
        };
        let cert_pem = read_file(&cert_path)?;
        let key_pem = file.key.reveal().map_err(CertError::Key)?;
        let Ok(key) = KeyPair::from_pem(&key_pem) else {
            return Err(CertError::Damaged(info_path));
        };
        let Ok(not_after) = OffsetDateTime::from_unix_timestamp(file.not_after) else {
            return Err(CertError::Damaged(info_path));
        };
        Ok(Some(Authority {
            id: file.id,
            cert_pem,
            not_after,
            key,
        }))
    }
}

/// Error code Windows gives when the user answers No in its Security Warning dialog.
#[cfg(windows)]
const ERROR_CANCELLED: i32 = 1223;

/// Turns a store error into [`CertError::Cancelled`] when the user said No.
///
/// * `error` - the error from the store.
#[cfg(windows)]
fn store_error(error: std::io::Error) -> CertError {
    if error.raw_os_error() == Some(ERROR_CANCELLED) {
        CertError::Cancelled
    } else {
        CertError::Store(error)
    }
}

/// The store of trusted root certificates. Renew goes through it, so its steps can be tested
/// without Windows' dialogs.
pub trait TrustStore {
    /// Adds a CA certificate. Windows asks the user first.
    ///
    /// * `der` - the certificate in DER.
    ///
    /// Returns [`CertError::Cancelled`] when the user says No.
    fn add(&self, der: &[u8]) -> Result<(), CertError>;

    /// Removes a CA certificate. Windows asks the user first.
    ///
    /// * `der` - the certificate in DER.
    ///
    /// Returns true when it was there and is gone, false when it was not there, or
    /// [`CertError::Cancelled`] when the user says No.
    fn remove(&self, der: &[u8]) -> Result<bool, CertError>;
}

/// The current user's trusted root store in Windows.
#[cfg(windows)]
#[derive(Debug, Clone, Copy, Default)]
pub struct WindowsTrustStore;

#[cfg(windows)]
impl TrustStore for WindowsTrustStore {
    fn add(&self, der: &[u8]) -> Result<(), CertError> {
        crate::platform::windows::add_trusted_root(der).map_err(store_error)
    }

    fn remove(&self, der: &[u8]) -> Result<bool, CertError> {
        crate::platform::windows::remove_trusted_root(der).map_err(store_error)
    }
}

#[cfg(windows)]
impl Authority {
    /// Tells whether Windows trusts this CA for the current user.
    ///
    /// Returns the answer, or an error when the store cannot be read.
    pub fn is_trusted(&self) -> Result<bool, CertError> {
        crate::platform::windows::is_trusted_root(&self.cert_der()?).map_err(store_error)
    }

    /// Adds this CA to the current user's trusted root store. Windows asks the user first;
    /// this waits for the answer, so call it off the UI thread.
    ///
    /// Returns [`CertError::Cancelled`] when the user says No.
    pub fn trust(&self) -> Result<(), CertError> {
        crate::platform::windows::add_trusted_root(&self.cert_der()?).map_err(store_error)
    }

    /// Takes this CA out of the current user's trusted root store. Windows asks the user first.
    ///
    /// Returns true when it was there and is gone, false when it was not there.
    pub fn untrust(&self) -> Result<bool, CertError> {
        crate::platform::windows::remove_trusted_root(&self.cert_der()?).map_err(store_error)
    }
}

/// Reads where the PenDevo CA of this data folder stands.
///
/// * `paths` - the PenDevo folders.
///
/// Returns the state, or an error when the files or the store cannot be read.
#[cfg(windows)]
pub fn trust_state(paths: &Paths) -> Result<TrustState, CertError> {
    let Some(authority) = Authority::load(paths)? else {
        return Ok(TrustState::None);
    };
    if authority.is_trusted()? {
        Ok(TrustState::Trusted)
    } else {
        Ok(TrustState::Made)
    }
}

/// Removes the saved CA files. Missing files are not an error.
///
/// * `paths` - the PenDevo folders.
///
/// Returns an error when a file exists but cannot be removed.
pub fn remove_authority(paths: &Paths) -> Result<(), CertError> {
    remove_file(&authority_cert_path(paths))?;
    remove_file(&authority_file_path(paths))
}

/// Saves a project certificate, its key and its info.
///
/// * `paths` - the PenDevo folders.
/// * `project` - the project name.
/// * `certificate` - what [`Authority::issue`] made.
///
/// Returns an error when a file cannot be written.
pub fn save_project_cert(
    paths: &Paths,
    project: &str,
    certificate: &ProjectCertificate,
) -> Result<(), CertError> {
    let files = project_cert_files(paths, project);
    let info = serde_json::to_string_pretty(&certificate.info)
        .map_err(|_| CertError::Damaged(files.info.clone()))?;
    write_file(&files.cert, &certificate.cert_pem)?;
    write_file(&files.key, &certificate.key_pem)?;
    write_file(&files.info, &info)
}

/// Reads the info of a project certificate.
///
/// * `paths` - the PenDevo folders.
/// * `project` - the project name.
///
/// Returns the info, or `None` when any of the three files is missing or the info is damaged,
/// so the caller makes a new certificate.
pub fn read_project_cert(paths: &Paths, project: &str) -> Option<CertificateInfo> {
    let files = project_cert_files(paths, project);
    if !files.cert.exists() || !files.key.exists() {
        return None;
    }
    let text = std::fs::read_to_string(&files.info).ok()?;
    serde_json::from_str(&text).ok()
}

/// Makes and saves a project certificate when there is none or [`CertificateInfo::needs_new`]
/// says so.
///
/// * `paths` - the PenDevo folders.
/// * `authority` - the CA.
/// * `project` - the project name.
/// * `names` - the project's DNS names.
/// * `now` - the current time.
///
/// Returns true when a new certificate was written.
pub fn ensure_project_cert(
    paths: &Paths,
    authority: &Authority,
    project: &str,
    names: &[String],
    now: OffsetDateTime,
) -> Result<bool, CertError> {
    if let Some(info) = read_project_cert(paths, project)
        && !info.needs_new(authority, names, now)
    {
        return Ok(false);
    }
    let certificate = authority.issue(names, now)?;
    save_project_cert(paths, project, &certificate)?;
    Ok(true)
}

/// Removes a project's certificate files. Missing files are not an error.
///
/// * `paths` - the PenDevo folders.
/// * `project` - the project name.
///
/// Returns an error when a file exists but cannot be removed.
pub fn remove_project_cert(paths: &Paths, project: &str) -> Result<(), CertError> {
    let files = project_cert_files(paths, project);
    remove_file(&files.cert)?;
    remove_file(&files.key)?;
    remove_file(&files.info)
}

/// Returns `<data>\certs\cacert-with-pendevo.pem`: the CA bundle with the PenDevo CA added.
///
/// * `paths` - the PenDevo folders.
pub fn trust_bundle_path(paths: &Paths) -> PathBuf {
    paths.certs().join("cacert-with-pendevo.pem")
}

/// Returns the CA file PHP should use (`curl.cainfo`, `openssl.cafile`). While local HTTPS is
/// set up (`ca.pem` exists) that is the bundle with the PenDevo CA added, so PHP can call
/// another project over HTTPS; the file is rewritten when its content would change. Otherwise
/// it is the bundle itself.
///
/// * `paths` - the PenDevo folders.
/// * `bundle` - the installed `cacert.pem`, if any.
///
/// Returns the file, or `None` when there is neither a bundle nor a CA.
pub fn php_trust_file(paths: &Paths, bundle: Option<&Path>) -> Option<PathBuf> {
    let Ok(authority) = std::fs::read_to_string(authority_cert_path(paths)) else {
        return bundle.map(Path::to_path_buf);
    };
    let mut text = match bundle {
        Some(file) => std::fs::read_to_string(file).unwrap_or_default(),
        None => String::new(),
    };
    if !text.is_empty() && !text.ends_with('\n') {
        text.push('\n');
    }
    text.push_str("\nPenDevo Local CA (local HTTPS)\n==============================\n");
    text.push_str(&authority);
    let combined = trust_bundle_path(paths);
    let current = std::fs::read_to_string(&combined).unwrap_or_default();
    if current != text
        && let Err(error) = write_file(&combined, &text)
    {
        tracing::warn!("could not write the PHP CA file with the PenDevo CA: {error}");
        return bundle.map(Path::to_path_buf);
    }
    Some(combined)
}

/// Returns the CA file for `NODE_EXTRA_CA_CERTS` (Node and Bun) while local HTTPS is set up.
///
/// * `paths` - the PenDevo folders.
pub fn node_extra_ca(paths: &Paths) -> Option<PathBuf> {
    let file = authority_cert_path(paths);
    if file.is_file() { Some(file) } else { None }
}

/// Returns a random serial number: 16 bytes, the first bit clear so it stays positive.
fn random_serial() -> Result<SerialNumber, CertError> {
    let mut bytes = [0u8; 16];
    fill_random(&mut bytes)?;
    bytes[0] &= 0x7f;
    Ok(SerialNumber::from(bytes.to_vec()))
}

/// Returns `count` random bytes as lowercase hex.
///
/// * `count` - how many bytes.
fn random_hex(count: usize) -> Result<String, CertError> {
    let mut bytes = vec![0u8; count];
    fill_random(&mut bytes)?;
    let mut text = String::with_capacity(count * 2);
    for byte in bytes {
        text.push_str(&format!("{byte:02x}"));
    }
    Ok(text)
}

/// Fills a buffer from the OS random source.
///
/// * `bytes` - the buffer.
fn fill_random(bytes: &mut [u8]) -> Result<(), CertError> {
    match getrandom::fill(bytes) {
        Ok(()) => Ok(()),
        Err(error) => Err(CertError::Key(std::io::Error::other(error.to_string()))),
    }
}

/// Writes a file, creating its folder.
///
/// * `path` - the file.
/// * `text` - its content.
fn write_file(path: &Path, text: &str) -> Result<(), CertError> {
    let result = match path.parent() {
        Some(folder) => std::fs::create_dir_all(folder),
        None => Ok(()),
    };
    let result = result.and_then(|()| std::fs::write(path, text));
    result.map_err(|source| CertError::File {
        path: path.to_path_buf(),
        source,
    })
}

/// Reads a text file.
///
/// * `path` - the file.
fn read_file(path: &Path) -> Result<String, CertError> {
    std::fs::read_to_string(path).map_err(|source| CertError::File {
        path: path.to_path_buf(),
        source,
    })
}

/// Removes a file; a missing file is fine.
///
/// * `path` - the file.
fn remove_file(path: &Path) -> Result<(), CertError> {
    match std::fs::remove_file(path) {
        Ok(()) => Ok(()),
        Err(error) if error.kind() == std::io::ErrorKind::NotFound => Ok(()),
        Err(source) => Err(CertError::File {
            path: path.to_path_buf(),
            source,
        }),
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use rustls_pki_types::{CertificateDer, ServerName, UnixTime};
    use webpki::{EndEntityCert, KeyUsage, anchor_from_trusted_cert};

    fn now() -> OffsetDateTime {
        OffsetDateTime::from_unix_timestamp(1_796_000_000).unwrap()
    }

    fn names(list: &[&str]) -> Vec<String> {
        let mut out = Vec::new();
        for name in list {
            out.push((*name).to_owned());
        }
        out
    }

    fn der(pem_text: &str) -> CertificateDer<'static> {
        CertificateDer::from(pem::parse(pem_text).unwrap().into_contents())
    }

    /// Checks a project certificate the way a TLS client does: chain to the CA, server use,
    /// validity at `at`, and every name.
    fn verify(
        authority: &Authority,
        cert: &ProjectCertificate,
        at: OffsetDateTime,
        name: &str,
    ) -> Result<(), webpki::Error> {
        let ca_der = der(authority.cert_pem());
        let anchor = anchor_from_trusted_cert(&ca_der).unwrap().to_owned();
        let leaf_der = der(&cert.cert_pem);
        let leaf = EndEntityCert::try_from(&leaf_der).unwrap();
        let time = UnixTime::since_unix_epoch(std::time::Duration::from_secs(
            u64::try_from(at.unix_timestamp()).unwrap(),
        ));
        leaf.verify_for_usage(
            &[webpki::ring::ECDSA_P256_SHA256],
            &[anchor],
            &[],
            time,
            KeyUsage::server_auth(),
            None,
            None,
        )?;
        let server = ServerName::try_from(name.to_owned()).unwrap();
        leaf.verify_is_valid_for_subject_name(&server)
    }

    #[test]
    fn project_certificate_chains_to_the_ca_for_every_name() {
        let authority = Authority::create(now()).unwrap();
        let list = names(&["shop.test", "admin.shop.test", "shop.localhost"]);
        let cert = authority.issue(&list, now()).unwrap();
        for name in &list {
            verify(&authority, &cert, now(), name).unwrap();
        }
        assert!(verify(&authority, &cert, now(), "other.localhost").is_err());
        assert!(cert.key_pem.contains("PRIVATE KEY"));
        assert_eq!(cert.info.names, list);
        assert_eq!(cert.info.ca, authority.id());
        assert_eq!(
            authority.cert_der().unwrap(),
            der(authority.cert_pem()).to_vec()
        );
    }

    #[test]
    fn validity_is_two_years_for_projects_and_ten_for_the_ca() {
        let authority = Authority::create(now()).unwrap();
        let cert = authority.issue(&names(&["shop.localhost"]), now()).unwrap();
        assert_eq!(
            cert.info.not_after,
            (now() + Duration::days(PROJECT_DAYS)).unix_timestamp()
        );
        assert_eq!(authority.not_after(), now() + Duration::days(CA_DAYS));
        let late = now() + Duration::days(PROJECT_DAYS + 1);
        assert!(verify(&authority, &cert, late, "shop.localhost").is_err());
        verify(
            &authority,
            &cert,
            now() - Duration::hours(12),
            "shop.localhost",
        )
        .unwrap();
    }

    #[test]
    fn another_ca_does_not_verify() {
        let first = Authority::create(now()).unwrap();
        let second = Authority::create(now()).unwrap();
        assert_ne!(first.id(), second.id());
        let cert = first.issue(&names(&["shop.localhost"]), now()).unwrap();
        assert!(verify(&second, &cert, now(), "shop.localhost").is_err());
    }

    #[test]
    fn renew_rules() {
        let authority = Authority::create(now()).unwrap();
        let list = names(&["shop.localhost", "shop.test"]);
        let info = authority.issue(&list, now()).unwrap().info;
        assert!(!info.needs_new(&authority, &list, now()));
        let reordered = names(&["shop.test", "shop.localhost"]);
        assert!(!info.needs_new(&authority, &reordered, now()));
        let more = names(&["shop.localhost", "shop.test", "api.shop.test"]);
        assert!(info.needs_new(&authority, &more, now()));
        let near_end = now() + Duration::days(PROJECT_DAYS - RENEW_DAYS + 1);
        assert!(info.needs_new(&authority, &list, near_end));
        let before_window = now() + Duration::days(PROJECT_DAYS - RENEW_DAYS - 1);
        assert!(!info.needs_new(&authority, &list, before_window));
        let other = Authority::create(now()).unwrap();
        assert!(info.needs_new(&other, &list, now()));
    }

    #[test]
    fn the_last_day_reads_as_day_month_year() {
        // 2036-12-06 12:00 UTC.
        assert_eq!(day_text(2_112_177_600), "6 Dec 2036");
        assert_eq!(day_text(0), "1 Jan 1970");
        assert_eq!(days_left(1_000 + 90 * 86_400, 1_000), 90);
        assert_eq!(days_left(1_000 + 90 * 86_400 - 1, 1_000), 89);
        assert_eq!(days_left(1_000, 1_001), -1);
    }

    #[cfg(windows)]
    #[test]
    fn a_staged_authority_replaces_the_current_one_only_when_promoted() {
        let paths = temp_paths("staged");
        let old = Authority::create(now()).unwrap();
        old.save(&paths).unwrap();
        let new = Authority::create(now()).unwrap();
        new.stage(&paths).unwrap();
        assert_eq!(Authority::load(&paths).unwrap().unwrap().id(), old.id());
        discard_staged_authority(&paths).unwrap();
        assert!(promote_staged_authority(&paths).is_err());
        assert_eq!(Authority::load(&paths).unwrap().unwrap().id(), old.id());
        new.stage(&paths).unwrap();
        promote_staged_authority(&paths).unwrap();
        let loaded = Authority::load(&paths).unwrap().unwrap();
        assert_eq!(loaded.id(), new.id());
        assert_eq!(loaded.cert_pem(), new.cert_pem());
        assert!(!staged_path(&authority_cert_path(&paths)).exists());
        assert!(!staged_path(&authority_file_path(&paths)).exists());
    }

    #[test]
    fn a_name_that_is_not_ascii_is_an_error() {
        // Project names are checked before this; rcgen still refuses what DNS cannot hold.
        let authority = Authority::create(now()).unwrap();
        assert!(authority.issue(&names(&["shöp.localhost"]), now()).is_err());
    }

    fn temp_paths(name: &str) -> Paths {
        let root = std::env::temp_dir()
            .join("pendevo-certs-tests")
            .join(name)
            .join(format!("{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&root);
        Paths::at(&root)
    }

    #[cfg(windows)]
    #[test]
    fn authority_saves_and_loads_with_the_key_encrypted() {
        let paths = temp_paths("authority");
        assert!(Authority::load(&paths).unwrap().is_none());
        let authority = Authority::create(now()).unwrap();
        authority.save(&paths).unwrap();
        let saved = std::fs::read_to_string(paths.certs().join("ca.json")).unwrap();
        assert!(!saved.contains("PRIVATE KEY"));
        let loaded = Authority::load(&paths).unwrap().unwrap();
        assert_eq!(loaded.id(), authority.id());
        assert_eq!(loaded.cert_pem(), authority.cert_pem());
        assert_eq!(loaded.not_after(), authority.not_after());
        // The loaded key still signs certificates that chain to the saved CA certificate.
        let cert = loaded.issue(&names(&["shop.localhost"]), now()).unwrap();
        verify(&authority, &cert, now(), "shop.localhost").unwrap();
        remove_authority(&paths).unwrap();
        assert!(Authority::load(&paths).unwrap().is_none());
    }

    #[cfg(windows)]
    #[test]
    fn a_damaged_authority_file_is_an_error() {
        let paths = temp_paths("damaged");
        let authority = Authority::create(now()).unwrap();
        authority.save(&paths).unwrap();
        std::fs::write(paths.certs().join("ca.json"), "{ not json").unwrap();
        assert!(matches!(
            Authority::load(&paths),
            Err(CertError::Damaged(_))
        ));
        let text = format!(
            "{{\"id\":\"{}\",\"not_after\":1,\"key\":\"00ff\"}}",
            authority.id()
        );
        std::fs::write(paths.certs().join("ca.json"), text).unwrap();
        assert!(matches!(Authority::load(&paths), Err(CertError::Key(_))));
    }

    #[test]
    fn ensure_project_cert_makes_once_and_again_when_names_change() {
        let paths = temp_paths("ensure");
        let authority = Authority::create(now()).unwrap();
        let list = names(&["shop.localhost"]);
        assert!(ensure_project_cert(&paths, &authority, "shop", &list, now()).unwrap());
        assert!(!ensure_project_cert(&paths, &authority, "shop", &list, now()).unwrap());
        let files = project_cert_files(&paths, "shop");
        assert!(files.cert.exists() && files.key.exists() && files.info.exists());
        let more = names(&["shop.localhost", "shop.test"]);
        assert!(ensure_project_cert(&paths, &authority, "shop", &more, now()).unwrap());
        assert_eq!(read_project_cert(&paths, "shop").unwrap().names, more);
        std::fs::remove_file(&files.key).unwrap();
        assert!(read_project_cert(&paths, "shop").is_none());
        assert!(ensure_project_cert(&paths, &authority, "shop", &more, now()).unwrap());
        std::fs::write(&files.info, "damaged").unwrap();
        assert!(ensure_project_cert(&paths, &authority, "shop", &more, now()).unwrap());
        remove_project_cert(&paths, "shop").unwrap();
        assert!(!files.cert.exists() && !files.key.exists() && !files.info.exists());
        remove_project_cert(&paths, "shop").unwrap();
    }

    #[test]
    fn php_and_node_trust_the_ca_only_while_it_exists() {
        let paths = temp_paths("trust");
        let bundle = paths.root().join("cacert.pem");
        std::fs::create_dir_all(paths.root()).unwrap();
        std::fs::write(&bundle, "PUBLIC ROOTS").unwrap();
        assert_eq!(php_trust_file(&paths, Some(&bundle)), Some(bundle.clone()));
        assert_eq!(php_trust_file(&paths, None), None);
        assert_eq!(node_extra_ca(&paths), None);

        std::fs::create_dir_all(paths.certs()).unwrap();
        std::fs::write(authority_cert_path(&paths), "PENDEVO CA").unwrap();
        let combined = php_trust_file(&paths, Some(&bundle)).unwrap();
        assert_eq!(combined, trust_bundle_path(&paths));
        let text = std::fs::read_to_string(&combined).unwrap();
        assert!(text.starts_with("PUBLIC ROOTS\n"), "{text}");
        assert!(text.ends_with("PENDEVO CA"), "{text}");
        assert_eq!(php_trust_file(&paths, None).unwrap(), combined);
        assert_eq!(node_extra_ca(&paths), Some(authority_cert_path(&paths)));
    }
}
