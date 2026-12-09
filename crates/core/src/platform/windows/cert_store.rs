//! The current user's trusted root store, for the local HTTPS certificate authority.

use std::ffi::{OsStr, c_void};
use std::io;
use std::ptr::null_mut;

use windows_sys::Win32::Security::Cryptography::{
    CERT_CONTEXT, CERT_STORE_ADD_USE_EXISTING, CERT_STORE_OPEN_EXISTING_FLAG,
    CERT_STORE_PROV_SYSTEM_W, CERT_STORE_READONLY_FLAG, CERT_SYSTEM_STORE_CURRENT_USER,
    CertAddEncodedCertificateToStore, CertCloseStore, CertDeleteCertificateFromStore,
    CertDuplicateCertificateContext, CertEnumCertificatesInStore, CertFreeCertificateContext,
    CertOpenStore, HCERTSTORE, PKCS_7_ASN_ENCODING, X509_ASN_ENCODING,
};

use super::to_wide_null;

/// Opens the current user's trusted root store ("Root"). Adding or removing a certificate there
/// makes Windows ask the user in its own Security Warning dialog; no UAC is needed.
///
/// * `read_only` - open it only to look.
///
/// Returns the store handle, closed with [`close_store`].
fn open_user_root_store(read_only: bool) -> io::Result<HCERTSTORE> {
    let name = to_wide_null(OsStr::new("Root"));
    let mut flags = CERT_SYSTEM_STORE_CURRENT_USER | CERT_STORE_OPEN_EXISTING_FLAG;
    if read_only {
        flags |= CERT_STORE_READONLY_FLAG;
    }
    // SAFETY: the provider is the system store provider, which takes a null-terminated wide
    // store name that outlives the call; no crypt provider handle is passed.
    let store = unsafe {
        CertOpenStore(
            CERT_STORE_PROV_SYSTEM_W,
            0,
            0,
            flags,
            name.as_ptr().cast::<c_void>(),
        )
    };
    if store.is_null() {
        return Err(io::Error::last_os_error());
    }
    Ok(store)
}

/// Closes a store opened by [`open_user_root_store`].
///
/// * `store` - the handle.
fn close_store(store: HCERTSTORE) {
    // SAFETY: the handle came from CertOpenStore and is closed once.
    unsafe {
        CertCloseStore(store, 0);
    }
}

/// Finds a certificate in a store by its exact DER bytes.
///
/// * `store` - an open store.
/// * `der` - the certificate.
///
/// Returns a context the caller owns (free it, or pass it to `CertDeleteCertificateFromStore`),
/// or null when the store does not hold it.
fn find_encoded(store: HCERTSTORE, der: &[u8]) -> *mut CERT_CONTEXT {
    let mut current: *mut CERT_CONTEXT = null_mut();
    loop {
        // SAFETY: the store is open; passing the previous context frees it, as the API says.
        current = unsafe { CertEnumCertificatesInStore(store, current) };
        if current.is_null() {
            return null_mut();
        }
        // SAFETY: a non-null context from the enumeration points at a valid CERT_CONTEXT whose
        // encoded bytes stay valid until the context is freed.
        let context = unsafe { &*current };
        // SAFETY: as above; the bytes stay valid while `current` is not freed.
        let encoded = unsafe {
            std::slice::from_raw_parts(context.pbCertEncoded, context.cbCertEncoded as usize)
        };
        if encoded == der {
            // SAFETY: duplicating keeps the context alive; the enumeration copy is freed next.
            let found = unsafe { CertDuplicateCertificateContext(current) };
            // SAFETY: the enumeration context is freed once and not used again.
            unsafe {
                CertFreeCertificateContext(current);
            }
            return found;
        }
    }
}

/// Tells whether the current user's trusted root store holds this certificate.
///
/// * `der` - the certificate in DER.
///
/// Returns true when it is there.
pub fn is_trusted_root(der: &[u8]) -> io::Result<bool> {
    let store = open_user_root_store(true)?;
    let found = find_encoded(store, der);
    let present = !found.is_null();
    if present {
        // SAFETY: the context came from find_encoded and is freed once.
        unsafe {
            CertFreeCertificateContext(found);
        }
    }
    close_store(store);
    Ok(present)
}

/// Adds a certificate to the current user's trusted root store. Windows shows its Security
/// Warning dialog and this call waits for the user's answer.
///
/// * `der` - the certificate in DER.
///
/// Returns an error when the user says No (`ERROR_CANCELLED`) or the store refuses it.
pub fn add_trusted_root(der: &[u8]) -> io::Result<()> {
    let Ok(length) = u32::try_from(der.len()) else {
        return Err(io::Error::from(io::ErrorKind::InvalidInput));
    };
    let store = open_user_root_store(false)?;
    // SAFETY: the store is open for writing and the bytes outlive the call; no context is
    // returned.
    let added = unsafe {
        CertAddEncodedCertificateToStore(
            store,
            X509_ASN_ENCODING | PKCS_7_ASN_ENCODING,
            der.as_ptr(),
            length,
            CERT_STORE_ADD_USE_EXISTING,
            null_mut(),
        )
    };
    let result = if added == 0 {
        Err(io::Error::last_os_error())
    } else {
        Ok(())
    };
    close_store(store);
    result
}

/// Removes a certificate from the current user's trusted root store. Windows asks the user
/// first, and this call waits for the answer.
///
/// * `der` - the certificate in DER.
///
/// Returns true when it was removed, false when the store did not hold it, or an error when
/// the user said No or the store refused.
pub fn remove_trusted_root(der: &[u8]) -> io::Result<bool> {
    let store = open_user_root_store(false)?;
    let found = find_encoded(store, der);
    if found.is_null() {
        close_store(store);
        return Ok(false);
    }
    // SAFETY: the context came from find_encoded; the call frees it whether or not it works.
    let deleted = unsafe { CertDeleteCertificateFromStore(found) };
    let result = if deleted == 0 {
        Err(io::Error::last_os_error())
    } else {
        Ok(true)
    };
    close_store(store);
    result
}
