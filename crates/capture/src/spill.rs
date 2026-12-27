//! The older part of a long replay buffer on the disk. Files of a fixed size are removed by the
//! system when nobody needs them any more, also after a crash.
use medalcraft_core::{
    Error, Result,
    media::{PacketData, PacketFile},
};
use std::{
    fs::File,
    path::{Path, PathBuf},
    sync::{
        Arc,
        atomic::{AtomicU64, Ordering},
        mpsc,
    },
};

/// A file is given back as a whole, so it must not hold too much.
pub(crate) const SEGMENT: u64 = 64 << 20;
/// The rest of the computer needs some room too.
const LEFT_FREE: u64 = 2 << 30;

#[derive(Debug)]
struct Segment {
    file: File,
    bytes: AtomicU64,
    /// All the files of one buffer together.
    live: Arc<AtomicU64>,
}

impl Segment {
    fn new(folder: &Path, live: Arc<AtomicU64>) -> Result<Self> {
        static NUMBER: AtomicU64 = AtomicU64::new(0);
        std::fs::create_dir_all(folder)?;
        let number = NUMBER.fetch_add(1, Ordering::Relaxed);
        let path = folder.join(format!("{}-{number}.part", std::process::id()));
        Ok(Self {
            file: temporary(&path)?,
            bytes: AtomicU64::new(0),
            live,
        })
    }

    /// Only the thread of the writer calls it.
    fn append(&self, data: &[u8]) -> Result<u64> {
        let at = self.len();
        write_at(&self.file, data, at)?;
        self.bytes.fetch_add(data.len() as u64, Ordering::Relaxed);
        self.live.fetch_add(data.len() as u64, Ordering::Relaxed);
        Ok(at)
    }

    fn len(&self) -> u64 {
        self.bytes.load(Ordering::Relaxed)
    }
}

impl Drop for Segment {
    fn drop(&mut self) {
        self.live.fetch_sub(self.len(), Ordering::Relaxed);
    }
}

impl PacketFile for Segment {
    fn read(&self, at: u64, to: &mut [u8]) -> Result<()> {
        Ok(read_at(&self.file, to, at)?)
    }
}

#[cfg(windows)]
fn temporary(path: &Path) -> std::io::Result<File> {
    use std::os::windows::fs::OpenOptionsExt;
    const DELETE_ON_CLOSE: u32 = 0x0400_0000;
    /// Stays in the cache of the system while there is room.
    const TEMPORARY: u32 = 0x100;
    std::fs::OpenOptions::new()
        .read(true)
        .write(true)
        .create_new(true)
        .share_mode(0)
        .attributes(TEMPORARY)
        .custom_flags(DELETE_ON_CLOSE)
        .open(path)
}

#[cfg(windows)]
fn write_at(file: &File, mut data: &[u8], mut at: u64) -> std::io::Result<()> {
    use std::os::windows::fs::FileExt;
    while !data.is_empty() {
        let done = file.seek_write(data, at)?;
        if done == 0 {
            return Err(std::io::ErrorKind::WriteZero.into());
        }
        data = &data[done..];
        at += done as u64;
    }
    Ok(())
}

#[cfg(windows)]
fn read_at(file: &File, mut to: &mut [u8], mut at: u64) -> std::io::Result<()> {
    use std::os::windows::fs::FileExt;
    while !to.is_empty() {
        let done = file.seek_read(to, at)?;
        if done == 0 {
            return Err(std::io::ErrorKind::UnexpectedEof.into());
        }
        to = &mut to[done..];
        at += done as u64;
    }
    Ok(())
}

#[cfg(unix)]
fn temporary(path: &Path) -> std::io::Result<File> {
    let file = std::fs::OpenOptions::new()
        .read(true)
        .write(true)
        .create_new(true)
        .open(path)?;
    // Without a name it lives as long as it is open.
    std::fs::remove_file(path)?;
    Ok(file)
}

#[cfg(unix)]
fn write_at(file: &File, data: &[u8], at: u64) -> std::io::Result<()> {
    std::os::unix::fs::FileExt::write_all_at(file, data, at)
}

#[cfg(unix)]
fn read_at(file: &File, to: &mut [u8], at: u64) -> std::io::Result<()> {
    std::os::unix::fs::FileExt::read_exact_at(file, to, at)
}

/// Packets on their way to the disk: the numbers tell the buffer where they belong.
pub(crate) struct Job {
    pub gop: u64,
    pub video: Vec<PacketData>,
    pub sound: u64,
    pub audio: Vec<PacketData>,
}

enum Order {
    Write(Job),
    /// The buffer was emptied: the open file is not needed any more.
    Close,
}

/// Writes on a thread of its own: the disk may be slow and the pictures must not wait.
pub(crate) struct Spill {
    orders: mpsc::Sender<Order>,
    done: std::sync::Mutex<mpsc::Receiver<Result<Job>>>,
    live: Arc<AtomicU64>,
}

impl Spill {
    pub fn new(folder: PathBuf) -> Result<Self> {
        let (orders, inbox) = mpsc::channel();
        let (outbox, done) = mpsc::channel();
        let live = Arc::new(AtomicU64::new(0));
        let counter = Arc::clone(&live);
        std::thread::Builder::new()
            .name("replay-disk".into())
            .spawn(move || {
                let mut open = None;
                while let Ok(order) = inbox.recv() {
                    let Order::Write(job) = order else {
                        open = None;
                        continue;
                    };
                    let done = write(job, &folder, &mut open, &counter);
                    if outbox.send(done).is_err() {
                        return;
                    }
                }
            })
            .map_err(|e| Error::backend(format!("spawn the writer of the buffer: {e}")))?;
        Ok(Self {
            orders,
            done: done.into(),
            live,
        })
    }

    pub fn send(&self, job: Job) {
        let _ = self.orders.send(Order::Write(job));
    }

    pub fn close(&self) {
        let _ = self.orders.send(Order::Close);
    }

    pub fn done(&self) -> Option<Result<Job>> {
        self.done.lock().ok()?.try_recv().ok()
    }

    /// Bytes on the disk, also those that only a clip being saved still needs.
    pub fn live(&self) -> u64 {
        self.live.load(Ordering::Relaxed)
    }
}

fn write(
    mut job: Job,
    folder: &Path,
    open: &mut Option<Arc<Segment>>,
    live: &Arc<AtomicU64>,
) -> Result<Job> {
    let parts = || job.video.iter().chain(&job.audio);
    let bytes: u64 = parts().map(|d| d.len() as u64).sum();
    let segment = match open.take() {
        Some(segment) if segment.len() + bytes <= SEGMENT => segment,
        _ => Arc::new(Segment::new(folder, Arc::clone(live))?),
    };
    if fs4::available_space(folder)? < LEFT_FREE + bytes {
        return Err(Error::backend("too little free space for the buffer"));
    }
    let mut places = Vec::with_capacity(job.video.len() + job.audio.len());
    for data in parts() {
        places.push((segment.append(&data.bytes()?)?, data.len() as u32));
    }
    let file: Arc<dyn PacketFile> = open.insert(segment).clone();
    let stored = job.video.iter_mut().chain(&mut job.audio);
    for (data, (at, len)) in stored.zip(places) {
        *data = PacketData::File {
            file: Arc::clone(&file),
            at,
            len,
        };
    }
    Ok(job)
}
