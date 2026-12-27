//! The share window of Windows. It asks for the files when it opens, so they are ready before.
use medalcraft_core::{Error, Result, share::ShareWindow};
use std::{cell::RefCell, path::PathBuf};
use windows::{
    ApplicationModel::DataTransfer::{
        DataPackage, DataPackageOperation, DataRequestedEventArgs, DataTransferManager,
    },
    Foundation::TypedEventHandler,
    Storage::{IStorageItem, StorageFile},
    Win32::{Foundation::HWND, UI::Shell::IDataTransferManagerInterop},
    core::{AgileReference, HSTRING, Interface, factory},
};
use windows_collections::IIterable;

pub fn is_available() -> bool {
    DataTransferManager::IsSupported().unwrap_or(false)
}

/// A file that may go to another thread.
type Item = AgileReference<IStorageItem>;

/// The files as the system knows them. Blocks, so not on a thread with windows.
fn items(files: &[PathBuf]) -> windows::core::Result<Vec<Item>> {
    let item = |file: &PathBuf| {
        // Only whole paths with `\\` are taken.
        let path = std::path::absolute(file)?;
        let file = StorageFile::GetFileFromPathAsync(&HSTRING::from(path.as_os_str()))?;
        AgileReference::new(&file.join()?.cast()?)
    };
    files.iter().map(item).collect()
}

/// Without a title the window says that there is nothing to share.
fn fill(data: &DataPackage, title: &str, items: &[Item]) -> windows::core::Result<()> {
    data.Properties()?.SetTitle(&HSTRING::from(title))?;
    data.SetRequestedOperation(DataPackageOperation::Copy)?;
    let items = items.iter().map(|i| i.resolve().map(Some));
    let items: Vec<_> = items.collect::<windows::core::Result<_>>()?;
    data.SetStorageItems(&IIterable::from(items), true)
}

#[derive(Default)]
pub struct ShareSheet {
    /// Who answers the window now; the one before must not answer it too.
    answering: RefCell<Option<(DataTransferManager, i64)>>,
}

impl ShareWindow for ShareSheet {
    fn show(&self, window: isize, title: &str, files: &[PathBuf]) -> Result<()> {
        let failed = |e: windows::core::Error| Error::backend(e.to_string());
        let items = std::thread::scope(|s| s.spawn(|| items(files)).join())
            .map_err(|_| Error::backend("no files to share"))?
            .map_err(failed)?;
        let named = Some(title).filter(|t| !t.is_empty());
        let title = named.unwrap_or("MedalCraft").to_owned();
        let window = HWND(window as *mut _);
        let open = || {
            let interop = factory::<DataTransferManager, IDataTransferManagerInterop>()?;
            // SAFETY: the window is ours and open, and this is its thread.
            let manager: DataTransferManager = unsafe { interop.GetForWindow(window) }?;
            if let Some((manager, old)) = self.answering.take() {
                manager.RemoveDataRequested(old)?;
            }
            let answer = TypedEventHandler::<_, DataRequestedEventArgs>::new(move |_, asked| {
                fill(&asked.ok()?.Request()?.Data()?, &title, &items)
            });
            let token = manager.DataRequested(&answer)?;
            self.answering.replace(Some((manager, token)));
            // SAFETY: as above.
            unsafe { interop.ShowShareUIForWindow(window) }
        };
        open().map_err(failed)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// What the chosen program would get. The window itself is never opened here.
    #[test]
    fn the_package_has_the_files_and_a_title() {
        let dir = tempfile::tempdir().unwrap();
        std::fs::create_dir(dir.path().join("Zażółć")).unwrap();
        // The library joins its paths with `/`.
        let files = ["a clip.mp4", "Zażółć/drugi (2).mp4"].map(|f| dir.path().join(f));
        for file in &files {
            std::fs::write(file, "x").unwrap();
        }
        let data = DataPackage::new().unwrap();
        fill(&data, "Mój klip", &items(&files).unwrap()).unwrap();
        let view = data.GetView().unwrap();
        assert_eq!(view.Properties().unwrap().Title().unwrap(), "Mój klip");
        assert_eq!(
            view.RequestedOperation().unwrap(),
            DataPackageOperation::Copy
        );
        let got = view.GetStorageItemsAsync().unwrap().join().unwrap();
        let names = (0..got.Size().unwrap()).map(|i| got.GetAt(i).unwrap().Path().unwrap());
        let names: Vec<_> = names.map(|p| PathBuf::from(p.to_os_string())).collect();
        let whole = |p: &PathBuf| p.canonicalize().unwrap();
        assert!(names.iter().map(whole).eq(files.iter().map(whole)));
        assert!(items(&[dir.path().join("not here.mp4")]).is_err());
    }
}
