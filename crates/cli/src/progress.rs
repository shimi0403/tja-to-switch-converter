//! Progress lines for the GUI: after each song the pipeline emits
//! `PROGRESS:cur/total` on stdout (parsed by `tja_to_switch_gui.ps1`
//! with `^PROGRESS:(\d+)/(\d+)$`).

use std::io::Write;

#[derive(Debug, Clone)]
pub struct Progress {
    cur: usize,
    total: usize,
}

impl Progress {
    pub fn new(total: usize) -> Self {
        Progress { cur: 0, total }
    }

    pub fn cur(&self) -> usize {
        self.cur
    }

    /// Value the next emitted line will show.
    pub fn next_cur(&self) -> usize {
        self.cur + 1
    }

    /// Advance by one song and print `PROGRESS:cur/total`.
    pub fn inc(&mut self) -> usize {
        self.cur += 1;
        println!("{}", format_progress(self.cur, self.total));
        let _ = std::io::stdout().flush();
        self.cur
    }
}

pub fn format_progress(cur: usize, total: usize) -> String {
    format!("PROGRESS:{cur}/{total}")
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn format_matches_gui_regex() {
        assert_eq!(format_progress(3, 10), "PROGRESS:3/10");
        assert_eq!(format_progress(0, 0), "PROGRESS:0/0");
        let mut p = Progress::new(2);
        assert_eq!(p.next_cur(), 1);
        assert_eq!(p.inc(), 1);
        assert_eq!(p.inc(), 2);
        assert_eq!(p.cur(), 2);
    }
}
