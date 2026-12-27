//! Files dragged out of a window of ours. The shell makes the object and the picture under the
//! cursor, the same as for files dragged out of a folder.
use std::{
    os::windows::ffi::OsStrExt,
    path::{Path, PathBuf},
};
use windows::Win32::{
    Foundation::{HGLOBAL, HWND},
    System::{
        Com::{DVASPECT_CONTENT, FORMATETC, IDataObject, STGMEDIUM, STGMEDIUM_0, TYMED_HGLOBAL},
        Memory::{GMEM_MOVEABLE, GlobalAlloc, GlobalLock, GlobalUnlock},
        Ole::{
            CF_HDROP, DROPEFFECT, DROPEFFECT_COPY, IDropSource, OleInitialize, OleUninitialize,
            ReleaseStgMedium,
        },
    },
    UI::{
        Shell::{
            Common::ITEMIDLIST, DROPFILES, ILCreateFromPathW, ILFree, SHCreateDataObject,
            SHDoDragDrop,
        },
        WindowsAndMessaging::{GetSystemMetrics, PostMessageW, SM_CXDRAG, SM_CYDRAG, WM_LBUTTONUP},
    },
};
use windows::core::{Error, HSTRING, Result};

/// The original always stays: a program that wants to move it gets nothing.
const ALLOWED: DROPEFFECT = DROPEFFECT_COPY;

struct Ole;

impl Ole {
    fn new() -> Result<Self> {
        // SAFETY: no preconditions; every success is paired with the call in `drop`.
        unsafe { OleInitialize(None) }.map(|()| Self)
    }
}

impl Drop for Ole {
    fn drop(&mut self) {
        // SAFETY: on the thread of `new`, because the type is neither sent nor kept.
        unsafe { OleUninitialize() };
    }
}

/// A file as the shell knows it.
struct Item(*mut ITEMIDLIST);

impl Item {
    fn new(path: &Path) -> Result<Self> {
        // SAFETY: the text lives through the call.
        let item = unsafe { ILCreateFromPathW(&HSTRING::from(path.as_os_str())) };
        match item.is_null() {
            true => Err(Error::from_thread()),
            false => Ok(Self(item)),
        }
    }
}

impl Drop for Item {
    fn drop(&mut self) {
        // SAFETY: made by `ILCreateFromPathW` and freed once.
        unsafe { ILFree(Some(self.0)) };
    }
}

fn data(files: &[PathBuf]) -> Result<IDataObject> {
    let items = files.iter().map(|f| Item::new(f));
    let items: Vec<Item> = items.collect::<Result<_>>()?;
    let list: Vec<*const ITEMIDLIST> = items.iter().map(|i| i.0.cast_const()).collect();
    // SAFETY: the items live through the call, which copies them. No folder: the items are
    // whole paths, so they may be in different places.
    let data: IDataObject = unsafe { SHCreateDataObject(None, Some(&list), None::<&IDataObject>) }?;
    // Most programs want the plain list of paths, which the shell adds only for one folder.
    let mut medium = STGMEDIUM {
        tymed: TYMED_HGLOBAL.0 as u32,
        u: STGMEDIUM_0 {
            hGlobal: paths(files)?,
        },
        ..Default::default()
    };
    // SAFETY: the object takes over the memory, unless it refuses.
    let taken = unsafe { data.SetData(&PATHS, &medium, true) };
    if taken.is_err() {
        // SAFETY: nobody else has the memory then.
        unsafe { ReleaseStgMedium(&mut medium) };
    }
    taken.map(|()| data)
}

const PATHS: FORMATETC = FORMATETC {
    cfFormat: CF_HDROP.0,
    ptd: std::ptr::null_mut(),
    dwAspect: DVASPECT_CONTENT.0,
    lindex: -1,
    tymed: TYMED_HGLOBAL.0 as u32,
};

/// The content of `CF_HDROP`: a header, then the paths with a zero after each and one more.
fn paths(files: &[PathBuf]) -> Result<HGLOBAL> {
    let mut names: Vec<u16> = Vec::new();
    for file in files {
        names.extend(file.as_os_str().encode_wide().chain([0]));
    }
    names.push(0);
    let header = DROPFILES {
        pFiles: size_of::<DROPFILES>() as u32,
        fWide: true.into(),
        ..Default::default()
    };
    let size = size_of::<DROPFILES>() + size_of_val(&names[..]);
    // SAFETY: both parts fit in the new block, which nobody else knows yet.
    unsafe {
        let memory = GlobalAlloc(GMEM_MOVEABLE, size)?;
        let at = GlobalLock(memory).cast::<u8>();
        if at.is_null() {
            return Err(Error::from_thread());
        }
        at.cast::<DROPFILES>().write_unaligned(header);
        let to = at.add(size_of::<DROPFILES>());
        to.copy_from_nonoverlapping(names.as_ptr().cast(), size_of_val(&names[..]));
        // Says that nothing holds it any more, which `windows` takes for an error.
        let _ = GlobalUnlock(memory);
        Ok(memory)
    }
}

/// Physical pixels in which a hand that shakes is not a drag yet.
pub fn tolerance() -> (i32, i32) {
    // SAFETY: no preconditions.
    unsafe { (GetSystemMetrics(SM_CXDRAG), GetSystemMetrics(SM_CYDRAG)) }
}

/// Carries the files until the button goes up. Only on the thread of the window and with the
/// button down. Whether something took them.
pub fn drag(window: isize, files: &[PathBuf]) -> Result<bool> {
    let _ole = Ole::new()?;
    let window = HWND(window as *mut _);
    let data = data(files)?;
    // SAFETY: the window belongs to this thread; the shell brings its own source.
    let effect = unsafe { SHDoDragDrop(Some(window), &data, None::<&IDropSource>, ALLOWED) };
    // The end of the press went to the drag. The window has to hear about it too, or it waits.
    // SAFETY: a message without pointers.
    let _ = unsafe {
        PostMessageW(
            Some(window),
            WM_LBUTTONUP,
            Default::default(),
            Default::default(),
        )
    };
    Ok(effect? != DROPEFFECT::default())
}

#[cfg(test)]
mod tests {
    use super::*;
    use windows::Win32::{
        System::Ole::{DROPEFFECT_LINK, DROPEFFECT_MOVE},
        UI::Shell::{DragQueryFileW, HDROP},
    };

    /// What a program under the cursor would read; nothing is dragged here.
    #[test]
    fn the_files_are_there_for_every_program() {
        let _ole = Ole::new().unwrap();
        let dir = tempfile::tempdir().unwrap();
        let other = dir.path().join("Zażółć gęślą");
        std::fs::create_dir(&other).unwrap();
        let files = [dir.path().join("a clip.mp4"), other.join("drugi (2).mp4")];
        for f in &files {
            std::fs::write(f, "x").unwrap();
        }
        let data = data(&files).unwrap();
        // SAFETY: the handle is read before it is freed.
        let read: Vec<PathBuf> = unsafe {
            data.QueryGetData(&PATHS).ok().unwrap();
            let mut medium = data.GetData(&PATHS).unwrap();
            let drop = HDROP(medium.u.hGlobal.0);
            let names = (0..DragQueryFileW(drop, u32::MAX, None)).map(|i| {
                let mut name = [0; 1024];
                let length = DragQueryFileW(drop, i, Some(&mut name)) as usize;
                PathBuf::from(String::from_utf16(&name[..length]).unwrap())
            });
            let names = names.collect();
            ReleaseStgMedium(&mut medium);
            names
        };
        let whole = |p: &PathBuf| p.canonicalize().unwrap();
        let (read, files) = (read.iter().map(whole), files.iter().map(whole));
        assert!(read.eq(files));
        assert!(super::data(&[dir.path().join("not here.mp4")]).is_err());
        assert_eq!(ALLOWED.0 & (DROPEFFECT_MOVE.0 | DROPEFFECT_LINK.0), 0);
        assert!(tolerance().0 > 0);
    }
}
