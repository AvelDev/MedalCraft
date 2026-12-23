//! How much of the graphics card a program uses, from the counters behind the Task Manager.
//! They describe the system, so the program itself is not asked for anything.
use crate::traces::Load;
use ::windows::{
    Win32::System::Performance::{
        PDH_FMT_COUNTERVALUE_ITEM_W, PDH_FMT_DOUBLE, PDH_HCOUNTER, PDH_HQUERY, PDH_MORE_DATA,
        PdhAddEnglishCounterW, PdhCloseQuery, PdhCollectQueryData, PdhGetFormattedCounterArrayW,
        PdhOpenQueryW,
    },
    core::HSTRING,
};

/// Opening the first one takes half a second, reading a fraction of a millisecond.
#[derive(Debug)]
pub struct Meter {
    query: PDH_HQUERY,
    counter: PDH_HCOUNTER,
}

// SAFETY: a PDH query belongs to no thread; it only must not be used by two at once, and
// every use here needs `&mut self`.
unsafe impl Send for Meter {}

impl Meter {
    pub fn new(pid: u32) -> Option<Self> {
        let path = HSTRING::from(format!(r"\GPU Engine(pid_{pid}_*)\Utilization Percentage"));
        let mut meter = Self {
            query: PDH_HQUERY::default(),
            counter: PDH_HCOUNTER::default(),
        };
        // SAFETY: the outputs are live, and the query is closed by `drop`, also after an error.
        unsafe {
            if PdhOpenQueryW(None, 0, &mut meter.query) != 0 {
                return None;
            }
            if PdhAddEnglishCounterW(meter.query, &path, 0, &mut meter.counter) != 0 {
                return None;
            }
            PdhCollectQueryData(meter.query);
        }
        Some(meter)
    }

    /// Average since the previous reading; `None` while the program does not use the card.
    pub fn read(&mut self) -> Option<Load> {
        let (mut bytes, mut count) = (0, 0);
        // SAFETY: the first call only asks for the size. The buffer of the second is aligned
        // for the items and as big as asked for; the names point into it.
        unsafe {
            if PdhCollectQueryData(self.query) != 0 {
                return None;
            }
            let (counter, format) = (self.counter, PDH_FMT_DOUBLE);
            let status =
                PdhGetFormattedCounterArrayW(counter, format, &mut bytes, &mut count, None);
            if status != PDH_MORE_DATA {
                return None;
            }
            let mut buffer = vec![0u64; bytes as usize / size_of::<u64>() + 1];
            let items: *mut PDH_FMT_COUNTERVALUE_ITEM_W = buffer.as_mut_ptr().cast();
            let status =
                PdhGetFormattedCounterArrayW(counter, format, &mut bytes, &mut count, Some(items));
            if status != 0 {
                return None;
            }
            let mut load = Load::default();
            for item in std::slice::from_raw_parts(items, count as usize) {
                let name = item.szName.to_string().unwrap_or_default();
                let engine = name.rsplit("engtype_").next().unwrap_or_default();
                let part = item.FmtValue.Anonymous.doubleValue as f32;
                if engine == "3D" || engine.starts_with("Graphics") {
                    load.draws += part;
                } else if engine.starts_with("Video") && !engine.contains("Encode") {
                    load.decodes += part;
                }
            }
            Some(load)
        }
    }
}

impl Drop for Meter {
    fn drop(&mut self) {
        // SAFETY: opened by `new` and closed only here; a null one was never opened.
        unsafe {
            if !self.query.is_invalid() {
                PdhCloseQuery(self.query);
            }
        }
    }
}
