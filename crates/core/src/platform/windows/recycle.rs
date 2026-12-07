//! Moving a folder to the Recycle Bin with the Windows Shell's file operation (roadmap 39.6),
//! with undo and no Windows dialog. When the Recycle Bin would not take the folder (a network
//! or removable drive, a folder too large for it, a Recycle Bin set to delete at once), the
//! Shell would delete it for good instead; this module refuses then and deletes nothing.
//!
//! How a refusal is found: the drive type is read first (network and removable drives have no
//! Recycle Bin), then `IFileOperation` runs with `FOF_ALLOWUNDO` and a progress sink. The
//! Shell calls the sink's `PreDeleteItem` before it removes an item, with
//! `TSF_DELETE_RECYCLE_IF_POSSIBLE` set only when the item goes to the Recycle Bin; without it
//! the sink answers `E_ABORT`, so nothing is deleted. `IFileOperation` needs a single-threaded
//! COM apartment, so the work runs on a thread of its own.

use std::ffi::c_void;
use std::path::{Component, Path, PathBuf, Prefix};
use std::ptr::null_mut;
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, AtomicU32, Ordering};

use windows_sys::Win32::Foundation::{E_ABORT, E_NOINTERFACE, S_OK};
use windows_sys::Win32::Storage::FileSystem::GetDriveTypeW;
use windows_sys::Win32::System::Com::{
    CLSCTX_ALL, COINIT_APARTMENTTHREADED, COINIT_DISABLE_OLE1DDE, CoCreateInstance, CoInitializeEx,
    CoUninitialize,
};
use windows_sys::Win32::System::WindowsProgramming::{DRIVE_REMOTE, DRIVE_REMOVABLE};
use windows_sys::Win32::UI::Shell::{
    FOF_ALLOWUNDO, FOF_NO_UI, FOFX_EARLYFAILURE, FileOperation, SHCreateItemFromParsingName,
    TSF_DELETE_RECYCLE_IF_POSSIBLE,
};
use windows_sys::core::{GUID, HRESULT};

use super::to_wide_null;

/// `IID_IUnknown`.
const IID_IUNKNOWN: GUID = GUID::from_u128(0x0000_0000_0000_0000_c000_0000_0000_0046);
/// `IID_IFileOperation`.
const IID_IFILE_OPERATION: GUID = GUID::from_u128(0x947a_ab5f_0a5c_4c13_b4d6_4bf7_836f_c9f8);
/// `IID_IShellItem`.
const IID_ISHELL_ITEM: GUID = GUID::from_u128(0x4382_6d1e_e718_42ee_bc55_a1e2_61c3_7bfe);
/// `IID_IFileOperationProgressSink`.
const IID_IPROGRESS_SINK: GUID = GUID::from_u128(0x04b0_f1a7_9490_44bc_96e1_4296_a312_52e2);

/// What moving a folder to the Recycle Bin came to.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum RecycleOutcome {
    /// The folder is in the Recycle Bin and gone from its place.
    Moved,
    /// The Recycle Bin would not take it, so Windows would have deleted it for good; nothing
    /// was deleted. The text says why.
    Refused(String),
    /// The move failed (the folder or a file in it open, no access); the text says why. The
    /// folder is still there.
    Failed(String),
}

/// Moves a folder to the Recycle Bin, with undo and no Windows dialog. Never deletes it for
/// good: when the Recycle Bin would not take it, the answer is [`RecycleOutcome::Refused`].
///
/// * `folder` - the folder, an absolute path.
///
/// Returns what happened.
pub fn move_to_recycle_bin(folder: &Path) -> RecycleOutcome {
    if !folder.is_absolute() {
        return RecycleOutcome::Failed(format!("{} is not a full path.", folder.display()));
    }
    if !folder.exists() {
        return RecycleOutcome::Failed(format!("{} is not there.", folder.display()));
    }
    if let Some(reason) = drive_without_recycle_bin(folder) {
        return RecycleOutcome::Refused(reason);
    }
    move_without_drive_check(folder)
}

/// Moves a folder to the Recycle Bin as [`move_to_recycle_bin`] does, without the drive type
/// check first, so the real test can show that the Shell's own refusal is caught too (a
/// network folder, which the Shell would delete for good). Not for other use.
///
/// * `folder` - the folder, an absolute path.
///
/// Returns what happened.
#[doc(hidden)]
pub fn move_without_drive_check(folder: &Path) -> RecycleOutcome {
    let owned = folder.to_path_buf();
    let worker = std::thread::Builder::new()
        .name("pendevo-recycle".to_owned())
        .spawn(move || recycle_on_this_thread(&owned));
    match worker {
        Ok(handle) => handle.join().unwrap_or_else(|_| {
            RecycleOutcome::Failed("the Recycle Bin move ended unexpectedly.".to_owned())
        }),
        Err(error) => RecycleOutcome::Failed(format!("could not start the move: {error}.")),
    }
}

/// Returns why a folder's drive has no Recycle Bin: a network folder or a removable drive.
///
/// * `folder` - the folder, an absolute path.
///
/// Returns the reason, or `None` when the drive may have one.
fn drive_without_recycle_bin(folder: &Path) -> Option<String> {
    let root = drive_root(folder)?;
    let wide = to_wide_null(root.as_os_str());
    // SAFETY: `wide` is a null-terminated UTF-16 path that outlives the call.
    let kind = unsafe { GetDriveTypeW(wide.as_ptr()) };
    match kind {
        DRIVE_REMOTE => Some(format!(
            "{} is on a network drive, which has no Recycle Bin",
            root.display()
        )),
        DRIVE_REMOVABLE => Some(format!(
            "{} is a removable drive, which has no Recycle Bin",
            root.display()
        )),
        _ => None,
    }
}

/// Returns the root of a path's drive (`D:\`), or `None` for a network path, which is
/// treated as a network drive by its caller through [`drive_without_recycle_bin`].
///
/// * `folder` - an absolute path.
fn drive_root(folder: &Path) -> Option<PathBuf> {
    match folder.components().next()? {
        Component::Prefix(prefix) => match prefix.kind() {
            Prefix::Disk(letter) | Prefix::VerbatimDisk(letter) => {
                Some(PathBuf::from(format!("{}:\\", char::from(letter))))
            }
            // A share: GetDriveTypeW reads `\\server\share\` as a network drive.
            Prefix::UNC(server, share) | Prefix::VerbatimUNC(server, share) => {
                Some(PathBuf::from(format!(
                    "\\\\{}\\{}\\",
                    server.to_string_lossy(),
                    share.to_string_lossy()
                )))
            }
            _ => None,
        },
        _ => None,
    }
}

/// Runs the Shell's file operation on the current thread, in a single-threaded apartment.
///
/// * `folder` - the folder.
fn recycle_on_this_thread(folder: &Path) -> RecycleOutcome {
    // SAFETY: a fresh thread joins a single-threaded apartment; it is left below only when
    // the join worked.
    let joined = unsafe {
        CoInitializeEx(
            std::ptr::null(),
            (COINIT_APARTMENTTHREADED | COINIT_DISABLE_OLE1DDE) as u32,
        )
    };
    if joined < 0 {
        return RecycleOutcome::Failed(format!("Windows COM did not start (0x{joined:08X})."));
    }
    let outcome = run_file_operation(folder);
    // SAFETY: matches the successful CoInitializeEx above on the same thread.
    unsafe { CoUninitialize() };
    outcome
}

/// The `IFileOperation` methods PenDevo calls, in vtable order; the others are placeholders.
#[repr(C)]
struct FileOperationVtbl {
    query_interface: usize,
    add_ref: usize,
    release: unsafe extern "system" fn(*mut c_void) -> u32,
    advise: unsafe extern "system" fn(*mut c_void, *mut c_void, *mut u32) -> HRESULT,
    unadvise: unsafe extern "system" fn(*mut c_void, u32) -> HRESULT,
    set_operation_flags: unsafe extern "system" fn(*mut c_void, u32) -> HRESULT,
    set_progress_message: usize,
    set_progress_dialog: usize,
    set_properties: usize,
    set_owner_window: usize,
    apply_properties_to_item: usize,
    apply_properties_to_items: usize,
    rename_item: usize,
    rename_items: usize,
    move_item: usize,
    move_items: usize,
    copy_item: usize,
    copy_items: usize,
    delete_item: unsafe extern "system" fn(*mut c_void, *mut c_void, *mut c_void) -> HRESULT,
    delete_items: usize,
    new_item: usize,
    perform_operations: unsafe extern "system" fn(*mut c_void) -> HRESULT,
    get_any_operations_aborted: unsafe extern "system" fn(*mut c_void, *mut i32) -> HRESULT,
}

/// The start of every COM object: its vtable pointer.
#[repr(C)]
struct ComObject<Vtbl> {
    vtbl: *const Vtbl,
}

/// The one `IUnknown` method PenDevo calls on a Shell item: `Release`.
#[repr(C)]
struct UnknownVtbl {
    query_interface: usize,
    add_ref: usize,
    release: unsafe extern "system" fn(*mut c_void) -> u32,
}

/// A COM interface pointer this code holds one reference on; released when dropped.
struct ComPointer {
    raw: *mut c_void,
}

impl ComPointer {
    /// Takes over a pointer a Windows call returned.
    ///
    /// * `raw` - the interface pointer; null is no object.
    ///
    /// Returns the owner, or `None` for null.
    fn new(raw: *mut c_void) -> Option<ComPointer> {
        (!raw.is_null()).then_some(ComPointer { raw })
    }
}

impl Drop for ComPointer {
    fn drop(&mut self) {
        // SAFETY: `raw` is a live COM object this value holds a reference on, so its first
        // field points at a vtable that starts with the IUnknown methods.
        let object = unsafe { &*self.raw.cast::<ComObject<UnknownVtbl>>() };
        // SAFETY: as above; the vtable pointer of a live object is valid.
        let vtbl = unsafe { &*object.vtbl };
        // SAFETY: Release on a live object, once for the one reference this value holds.
        unsafe { (vtbl.release)(self.raw) };
    }
}

/// An `IFileOperation`, with the methods PenDevo calls.
struct FileOperationObject {
    pointer: ComPointer,
    vtbl: &'static FileOperationVtbl,
}

impl FileOperationObject {
    /// Creates the Shell's file operation object.
    ///
    /// Returns the object, or the error code.
    fn create() -> Result<FileOperationObject, HRESULT> {
        let mut raw: *mut c_void = null_mut();
        // SAFETY: the class and interface ids are valid GUIDs that outlive the call, and
        // `raw` receives an interface pointer this code then owns.
        let created = unsafe {
            CoCreateInstance(
                &FileOperation,
                null_mut(),
                CLSCTX_ALL,
                &IID_IFILE_OPERATION,
                &raw mut raw,
            )
        };
        if created < 0 {
            return Err(created);
        }
        let pointer = ComPointer::new(raw).ok_or(created)?;
        // SAFETY: a live IFileOperation's first field points at its vtable, which has this
        // layout and lives as long as the class is loaded (for the whole call).
        let object = unsafe { &*raw.cast::<ComObject<FileOperationVtbl>>() };
        // SAFETY: as above.
        let vtbl = unsafe { &*object.vtbl };
        Ok(FileOperationObject { pointer, vtbl })
    }

    /// `Advise`: the sink gets the progress calls.
    fn advise(&self, sink: *mut c_void) -> Result<u32, HRESULT> {
        let mut cookie = 0u32;
        // SAFETY: the object and the sink are live COM objects; `cookie` is writable.
        let result = unsafe { (self.vtbl.advise)(self.pointer.raw, sink, &raw mut cookie) };
        if result < 0 { Err(result) } else { Ok(cookie) }
    }

    /// `Unadvise`.
    fn unadvise(&self, cookie: u32) {
        // SAFETY: the object is live and `cookie` came from its Advise.
        let _ = unsafe { (self.vtbl.unadvise)(self.pointer.raw, cookie) };
    }

    /// `SetOperationFlags`.
    fn set_flags(&self, flags: u32) -> HRESULT {
        // SAFETY: the object is live.
        unsafe { (self.vtbl.set_operation_flags)(self.pointer.raw, flags) }
    }

    /// `DeleteItem`, with no sink of its own.
    fn delete_item(&self, item: &ComPointer) -> HRESULT {
        // SAFETY: the object and the item are live; a null sink is allowed.
        unsafe { (self.vtbl.delete_item)(self.pointer.raw, item.raw, null_mut()) }
    }

    /// `PerformOperations`.
    fn perform(&self) -> HRESULT {
        // SAFETY: the object is live.
        unsafe { (self.vtbl.perform_operations)(self.pointer.raw) }
    }

    /// `GetAnyOperationsAborted`.
    fn any_aborted(&self) -> bool {
        let mut aborted = 0i32;
        // SAFETY: the object is live; `aborted` is writable.
        let _ =
            unsafe { (self.vtbl.get_any_operations_aborted)(self.pointer.raw, &raw mut aborted) };
        aborted != 0
    }
}

/// Returns the Shell item of a folder.
///
/// * `folder` - the folder.
fn shell_item(folder: &Path) -> Result<ComPointer, HRESULT> {
    let wide = to_wide_null(folder.as_os_str());
    let mut raw: *mut c_void = null_mut();
    // SAFETY: `wide` is a null-terminated UTF-16 path; `raw` receives an IShellItem.
    let parsed = unsafe {
        SHCreateItemFromParsingName(wide.as_ptr(), null_mut(), &IID_ISHELL_ITEM, &raw mut raw)
    };
    if parsed < 0 {
        return Err(parsed);
    }
    ComPointer::new(raw).ok_or(parsed)
}

/// Deletes a folder through `IFileOperation` with undo, aborting when it would not go to the
/// Recycle Bin.
///
/// * `folder` - the folder.
fn run_file_operation(folder: &Path) -> RecycleOutcome {
    let failed = |what: &str, code: HRESULT| {
        RecycleOutcome::Failed(format!("Windows could not {what} (0x{code:08X})."))
    };
    let operation = match FileOperationObject::create() {
        Ok(operation) => operation,
        Err(code) => return failed("start a file operation", code),
    };
    let item = match shell_item(folder) {
        Ok(item) => item,
        Err(code) => return failed("read the folder", code),
    };
    let refused = Arc::new(AtomicBool::new(false));
    let Some(sink) = ComPointer::new(new_sink(Arc::clone(&refused))) else {
        return RecycleOutcome::Failed("PenDevo could not watch the move.".to_owned());
    };
    let cookie = match operation.advise(sink.raw) {
        Ok(cookie) => cookie,
        Err(code) => return failed("watch the file operation", code),
    };
    let flags = FOF_ALLOWUNDO | FOF_NO_UI | FOFX_EARLYFAILURE;
    let mut result = operation.set_flags(flags);
    if result >= 0 {
        result = operation.delete_item(&item);
    }
    let outcome = if result < 0 {
        failed("prepare the move", result)
    } else {
        let performed = operation.perform();
        let aborted = operation.any_aborted();
        if refused.load(Ordering::SeqCst) {
            RecycleOutcome::Refused(
                "the Recycle Bin cannot take it (it is too large for the Recycle Bin, or the \
                 Recycle Bin of this drive deletes files at once)"
                    .to_owned(),
            )
        } else if performed < 0 || aborted {
            RecycleOutcome::Failed(move_failure(performed))
        } else if folder.exists() {
            RecycleOutcome::Failed(
                "it is still there after the move; the folder or a file in it may be open."
                    .to_owned(),
            )
        } else {
            RecycleOutcome::Moved
        }
    };
    operation.unadvise(cookie);
    outcome
}

/// Returns why the Shell did not move a folder, from its error code: a file or folder in it
/// open (a sharing violation or a refused access), or the code alone. It does not say who has
/// it open: Windows does not tell.
///
/// * `code` - the code the file operation gave; `S_OK` when it only reported an abort.
fn move_failure(code: HRESULT) -> String {
    /// `COPYENGINE_E_SHARING_VIOLATION_SRC`: the item is open elsewhere.
    const SHARING_VIOLATION_SRC: HRESULT = 0x8027_0021_u32.cast_signed();
    /// `HRESULT_FROM_WIN32(ERROR_SHARING_VIOLATION)`.
    const SHARING_VIOLATION: HRESULT = 0x8007_0020_u32.cast_signed();
    /// `E_ACCESSDENIED`: also what renaming a folder gives while a folder inside it is open.
    const ACCESS_DENIED: HRESULT = 0x8007_0005_u32.cast_signed();
    match code {
        SHARING_VIOLATION_SRC | SHARING_VIOLATION | ACCESS_DENIED => format!(
            "Windows could not move it to the Recycle Bin: the folder or a file in it is open \
             (0x{code:08X})."
        ),
        _ => format!("Windows could not move it to the Recycle Bin (0x{code:08X})."),
    }
}

/// The progress sink: a COM object that answers `PreDeleteItem` with `E_ABORT` when the item
/// would not go to the Recycle Bin, and `S_OK` to everything else.
#[repr(C)]
struct ProgressSink {
    vtbl: *const ProgressSinkVtbl,
    references: AtomicU32,
    refused: Arc<AtomicBool>,
}

/// Makes a progress sink with one reference, for the caller to release.
///
/// * `refused` - set when the sink stopped a delete that would not be undoable.
///
/// Returns the object as a COM pointer.
fn new_sink(refused: Arc<AtomicBool>) -> *mut c_void {
    let sink = Box::new(ProgressSink {
        vtbl: &SINK_VTBL,
        references: AtomicU32::new(1),
        refused,
    });
    Box::into_raw(sink).cast()
}

/// The vtable of `IFileOperationProgressSink`, in its order.
#[repr(C)]
struct ProgressSinkVtbl {
    query_interface:
        unsafe extern "system" fn(*mut c_void, *const GUID, *mut *mut c_void) -> HRESULT,
    add_ref: unsafe extern "system" fn(*mut c_void) -> u32,
    release: unsafe extern "system" fn(*mut c_void) -> u32,
    start_operations: unsafe extern "system" fn(*mut c_void) -> HRESULT,
    finish_operations: unsafe extern "system" fn(*mut c_void, HRESULT) -> HRESULT,
    pre_rename_item:
        unsafe extern "system" fn(*mut c_void, u32, *mut c_void, *const u16) -> HRESULT,
    post_rename_item: unsafe extern "system" fn(
        *mut c_void,
        u32,
        *mut c_void,
        *const u16,
        HRESULT,
        *mut c_void,
    ) -> HRESULT,
    pre_move_item: unsafe extern "system" fn(
        *mut c_void,
        u32,
        *mut c_void,
        *mut c_void,
        *const u16,
    ) -> HRESULT,
    post_move_item: unsafe extern "system" fn(
        *mut c_void,
        u32,
        *mut c_void,
        *mut c_void,
        *const u16,
        HRESULT,
        *mut c_void,
    ) -> HRESULT,
    pre_copy_item: unsafe extern "system" fn(
        *mut c_void,
        u32,
        *mut c_void,
        *mut c_void,
        *const u16,
    ) -> HRESULT,
    post_copy_item: unsafe extern "system" fn(
        *mut c_void,
        u32,
        *mut c_void,
        *mut c_void,
        *const u16,
        HRESULT,
        *mut c_void,
    ) -> HRESULT,
    pre_delete_item: unsafe extern "system" fn(*mut c_void, u32, *mut c_void) -> HRESULT,
    post_delete_item:
        unsafe extern "system" fn(*mut c_void, u32, *mut c_void, HRESULT, *mut c_void) -> HRESULT,
    pre_new_item: unsafe extern "system" fn(*mut c_void, u32, *mut c_void, *const u16) -> HRESULT,
    post_new_item: unsafe extern "system" fn(
        *mut c_void,
        u32,
        *mut c_void,
        *const u16,
        *const u16,
        u32,
        HRESULT,
        *mut c_void,
    ) -> HRESULT,
    update_progress: unsafe extern "system" fn(*mut c_void, u32, u32) -> HRESULT,
    reset_timer: unsafe extern "system" fn(*mut c_void) -> HRESULT,
    pause_timer: unsafe extern "system" fn(*mut c_void) -> HRESULT,
    resume_timer: unsafe extern "system" fn(*mut c_void) -> HRESULT,
}

/// The one vtable every sink points at.
static SINK_VTBL: ProgressSinkVtbl = ProgressSinkVtbl {
    query_interface: sink_query_interface,
    add_ref: sink_add_ref,
    release: sink_release,
    start_operations: sink_ok,
    finish_operations: sink_finish,
    pre_rename_item: sink_pre_rename,
    post_rename_item: sink_post_rename,
    pre_move_item: sink_pre_move,
    post_move_item: sink_post_move,
    pre_copy_item: sink_pre_move,
    post_copy_item: sink_post_move,
    pre_delete_item: sink_pre_delete,
    post_delete_item: sink_post_delete,
    pre_new_item: sink_pre_rename,
    post_new_item: sink_post_new,
    update_progress: sink_update_progress,
    reset_timer: sink_ok,
    pause_timer: sink_ok,
    resume_timer: sink_ok,
};

/// `QueryInterface`: the sink is an `IUnknown` and an `IFileOperationProgressSink`.
unsafe extern "system" fn sink_query_interface(
    this: *mut c_void,
    iid: *const GUID,
    object: *mut *mut c_void,
) -> HRESULT {
    if object.is_null() {
        return E_NOINTERFACE;
    }
    // SAFETY: COM passes a valid interface id.
    let wanted = unsafe { &*iid };
    if guid_eq(wanted, &IID_IUNKNOWN) || guid_eq(wanted, &IID_IPROGRESS_SINK) {
        // SAFETY: `this` is a live sink made by `new_sink`.
        unsafe { sink_add_ref(this) };
        // SAFETY: COM passes a writable out pointer (checked for null above).
        unsafe { *object = this };
        S_OK
    } else {
        // SAFETY: as above.
        unsafe { *object = null_mut() };
        E_NOINTERFACE
    }
}

/// Returns whether two GUIDs are the same.
fn guid_eq(first: &GUID, second: &GUID) -> bool {
    first.data1 == second.data1
        && first.data2 == second.data2
        && first.data3 == second.data3
        && first.data4 == second.data4
}

/// `AddRef`.
unsafe extern "system" fn sink_add_ref(this: *mut c_void) -> u32 {
    // SAFETY: `this` is a live sink made by `ProgressSink::new`.
    let sink = unsafe { &*this.cast::<ProgressSink>() };
    sink.references.fetch_add(1, Ordering::SeqCst) + 1
}

/// `Release`: frees the sink at the last reference.
unsafe extern "system" fn sink_release(this: *mut c_void) -> u32 {
    // SAFETY: `this` is a live sink made by `ProgressSink::new`.
    let left = unsafe { &*this.cast::<ProgressSink>() }
        .references
        .fetch_sub(1, Ordering::SeqCst)
        - 1;
    if left == 0 {
        // SAFETY: the last reference is gone, so nothing uses the box any more; it was made
        // by `Box::into_raw` in `ProgressSink::new`.
        drop(unsafe { Box::from_raw(this.cast::<ProgressSink>()) });
    }
    left
}

/// `PreDeleteItem`: stops a delete that would not go to the Recycle Bin.
unsafe extern "system" fn sink_pre_delete(
    this: *mut c_void,
    flags: u32,
    _item: *mut c_void,
) -> HRESULT {
    if flags & (TSF_DELETE_RECYCLE_IF_POSSIBLE as u32) != 0 {
        return S_OK;
    }
    // SAFETY: `this` is a live sink made by `ProgressSink::new`.
    let sink = unsafe { &*this.cast::<ProgressSink>() };
    sink.refused.store(true, Ordering::SeqCst);
    E_ABORT
}

/// The methods with nothing to do.
unsafe extern "system" fn sink_ok(_this: *mut c_void) -> HRESULT {
    S_OK
}

/// `FinishOperations`.
unsafe extern "system" fn sink_finish(_this: *mut c_void, _result: HRESULT) -> HRESULT {
    S_OK
}

/// `PreRenameItem` and `PreNewItem`.
unsafe extern "system" fn sink_pre_rename(
    _this: *mut c_void,
    _flags: u32,
    _item: *mut c_void,
    _name: *const u16,
) -> HRESULT {
    S_OK
}

/// `PostRenameItem`.
unsafe extern "system" fn sink_post_rename(
    _this: *mut c_void,
    _flags: u32,
    _item: *mut c_void,
    _name: *const u16,
    _result: HRESULT,
    _created: *mut c_void,
) -> HRESULT {
    S_OK
}

/// `PreMoveItem` and `PreCopyItem`.
unsafe extern "system" fn sink_pre_move(
    _this: *mut c_void,
    _flags: u32,
    _item: *mut c_void,
    _destination: *mut c_void,
    _name: *const u16,
) -> HRESULT {
    S_OK
}

/// `PostMoveItem` and `PostCopyItem`.
unsafe extern "system" fn sink_post_move(
    _this: *mut c_void,
    _flags: u32,
    _item: *mut c_void,
    _destination: *mut c_void,
    _name: *const u16,
    _result: HRESULT,
    _created: *mut c_void,
) -> HRESULT {
    S_OK
}

/// `PostDeleteItem`.
unsafe extern "system" fn sink_post_delete(
    _this: *mut c_void,
    _flags: u32,
    _item: *mut c_void,
    _result: HRESULT,
    _created: *mut c_void,
) -> HRESULT {
    S_OK
}

/// `PostNewItem`.
unsafe extern "system" fn sink_post_new(
    _this: *mut c_void,
    _flags: u32,
    _folder: *mut c_void,
    _name: *const u16,
    _template: *const u16,
    _attributes: u32,
    _result: HRESULT,
    _item: *mut c_void,
) -> HRESULT {
    S_OK
}

/// `UpdateProgress`.
unsafe extern "system" fn sink_update_progress(
    _this: *mut c_void,
    _total: u32,
    _done: u32,
) -> HRESULT {
    S_OK
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn drive_roots_are_read_from_paths() {
        assert_eq!(
            drive_root(Path::new("D:\\www\\shop")),
            Some(PathBuf::from("D:\\"))
        );
        assert_eq!(
            drive_root(Path::new("\\\\server\\share\\www\\shop")),
            Some(PathBuf::from("\\\\server\\share\\"))
        );
        assert_eq!(drive_root(Path::new("www\\shop")), None);
    }

    #[test]
    fn a_missing_or_relative_folder_is_not_moved() {
        assert!(matches!(
            move_to_recycle_bin(Path::new("www\\shop")),
            RecycleOutcome::Failed(_)
        ));
        let missing = std::env::temp_dir().join("pendevo-recycle-missing-folder");
        assert!(matches!(
            move_to_recycle_bin(&missing),
            RecycleOutcome::Failed(_)
        ));
    }
}
