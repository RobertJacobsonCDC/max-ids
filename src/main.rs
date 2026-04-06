use indicatif::{MultiProgress, ProgressBar, ProgressStyle};
use memchr::memchr;
use std::env;
use std::ffi::OsStr;
use std::fs::{self, File};
use std::io::{self, BufRead, BufReader};
use std::path::{Path, PathBuf};
use walkdir::WalkDir;

const BUFFER_CAPACITY: usize = 256 * 1024;
const SCRATCH_CAPACITY: usize = 1 * 1024;
const HOME_PREFIX_LEN: usize = 11;
const SCHOOL_PUBLIC_PREFIX_LEN: usize = 11;
const SCHOOL_PRIVATE_PREFIX_LEN: usize = 10; // 5-digit county + xprvx
const WORK_PREFIX_LEN: usize = 11;
const PRIVATE_SCHOOL_MARKER: &[u8] = b"xprvx";

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
struct CategoryStats {
    seq_max: Option<u64>,
    len_max: usize,
    len_min: Option<usize>,
    malformed: u64,
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
struct FileStats {
    home: CategoryStats,
    school_public: CategoryStats,
    school_private: CategoryStats,
    work: CategoryStats,
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
struct GlobalStats {
    home: CategoryStats,
    school_public: CategoryStats,
    school_private: CategoryStats,
    work: CategoryStats,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum SchoolKind {
    Public,
    Private,
}

#[derive(Clone, Copy, Debug)]
struct ColumnIndices {
    home: usize,
    school: usize,
    work: usize,
    max_index: usize,
}

struct LineSource<R: BufRead> {
    reader: R,
    scratch: Vec<u8>,
}

impl<R: BufRead> LineSource<R> {
    fn new(reader: R) -> Self {
        Self {
            reader,
            scratch: Vec::with_capacity(SCRATCH_CAPACITY),
        }
    }

    fn next_line<T, F>(&mut self, f: F) -> io::Result<Option<T>>
    where
        F: FnOnce(&[u8]) -> T,
    {
        loop {
            let buffer = self.reader.fill_buf()?;

            if buffer.is_empty() {
                if self.scratch.is_empty() {
                    return Ok(None);
                }

                let line = trim_cr(&self.scratch);
                let result = f(line);
                self.scratch.clear();
                return Ok(Some(result));
            }

            if let Some(newline_pos) = memchr(b'\n', buffer) {
                if self.scratch.is_empty() {
                    let line = trim_cr(&buffer[..newline_pos]);
                    let result = f(line);
                    self.reader.consume(newline_pos + 1);
                    return Ok(Some(result));
                }

                self.scratch.extend_from_slice(&buffer[..newline_pos]);
                let line = trim_cr(&self.scratch);
                let result = f(line);
                self.scratch.clear();
                self.reader.consume(newline_pos + 1);
                return Ok(Some(result));
            }

            self.scratch.extend_from_slice(buffer);
            let consumed = buffer.len();
            self.reader.consume(consumed);
        }
    }
}

struct CsvFieldIter<'a> {
    line: &'a [u8],
    start: usize,
    finished: bool,
}

impl<'a> CsvFieldIter<'a> {
    fn new(line: &'a [u8]) -> Self {
        Self {
            line,
            start: 0,
            finished: false,
        }
    }
}

impl<'a> Iterator for CsvFieldIter<'a> {
    type Item = &'a [u8];

    fn next(&mut self) -> Option<Self::Item> {
        if self.finished {
            return None;
        }

        if self.start > self.line.len() {
            self.finished = true;
            return None;
        }

        let remaining = &self.line[self.start..];
        if let Some(comma_pos) = memchr(b',', remaining) {
            let end = self.start + comma_pos;
            let field = &self.line[self.start..end];
            self.start = end + 1;
            Some(field)
        } else {
            let field = &self.line[self.start..];
            self.start = self.line.len() + 1;
            self.finished = true;
            Some(field)
        }
    }
}

fn main() {
    if let Err(error) = run() {
        eprintln!("Error: {error}");
        std::process::exit(1);
    }
}

fn run() -> Result<(), Box<dyn std::error::Error>> {
    let root = parse_args()?;
    let root_display = fs::canonicalize(&root).unwrap_or(root.clone());
    let mut files = find_csv_files(&root)?;
    files.sort_unstable();

    if files.is_empty() {
        return Err(format!("no CSV files found under: {}", root_display.display()).into());
    }

    let progress_group = MultiProgress::new();

    let progress_bar = progress_group.add(ProgressBar::new(files.len() as u64));
    progress_bar.set_style(
        ProgressStyle::with_template(
            "[{elapsed_precise}] {bar:40.cyan/blue} {pos:>4}/{len:<4} files",
        )?
        .progress_chars("##-"),
    );

    let status_bar = progress_group.add(ProgressBar::new_spinner());
    status_bar.set_style(ProgressStyle::with_template("{msg}")?);

    let mut global = GlobalStats::default();
    status_bar.set_message(status_message(&global));

    for path in &files {
        let file_stats = process_file(path)?;
        progress_bar.inc(1);

        if merge_file_stats(&mut global, file_stats) {
            status_bar.set_message(status_message(&global));
        }
    }

    progress_bar.finish_and_clear();
    status_bar.finish_and_clear();

    println!("Root: {}", root_display.display());
    println!("CSV files: {}", files.len());
    println!();
    println!("Final maxima:");
    print_category_summary("home", &global.home);
    print_category_summary("school_public", &global.school_public);
    print_category_summary("school_private", &global.school_private);
    print_category_summary("work", &global.work);

    Ok(())
}

fn parse_args() -> Result<PathBuf, Box<dyn std::error::Error>> {
    let mut args = env::args_os();
    let program = args.next().unwrap_or_default();

    match (args.next(), args.next()) {
        (Some(flag), None) if flag == OsStr::new("-h") || flag == OsStr::new("--help") => {
            print_usage(&program);
            std::process::exit(0);
        }
        (Some(path), None) => {
            let path = PathBuf::from(path);
            if !path.exists() {
                return Err(format!("directory does not exist: {}", path.display()).into());
            }
            if !path.is_dir() {
                return Err(format!("not a directory: {}", path.display()).into());
            }
            Ok(path)
        }
        _ => {
            print_usage(&program);
            Err("expected exactly one directory argument".into())
        }
    }
}

fn print_usage(program: &OsStr) {
    eprintln!("Usage: {} <directory>", Path::new(program).display());
}

fn find_csv_files(root: &Path) -> Result<Vec<PathBuf>, Box<dyn std::error::Error>> {
    let mut files = Vec::new();

    for entry in WalkDir::new(root) {
        let entry = entry?;
        if !entry.file_type().is_file() {
            continue;
        }
        if entry.path().extension() == Some(OsStr::new("csv")) {
            files.push(entry.into_path());
        }
    }

    Ok(files)
}

fn process_file(path: &Path) -> Result<FileStats, Box<dyn std::error::Error>> {
    let file = File::open(path)?;
    let reader = BufReader::with_capacity(BUFFER_CAPACITY, file);
    let mut source = LineSource::new(reader);

    let columns = match source.next_line(parse_header_columns)? {
        Some(columns) => columns.map_err(|error| format!("{}: {error}", path.display()))?,
        None => return Err(format!("{}: empty CSV file", path.display()).into()),
    };

    let mut stats = FileStats::default();

    while let Some(()) = source.next_line(|line| parse_row(line, columns, &mut stats))? {}

    Ok(stats)
}

fn parse_header_columns(line: &[u8]) -> Result<ColumnIndices, Box<dyn std::error::Error>> {
    let line = strip_utf8_bom(line);
    let mut home = None;
    let mut school = None;
    let mut work = None;

    for (index, field) in CsvFieldIter::new(line).enumerate() {
        if field == b"homeId" {
            home = Some(index);
        } else if field == b"schoolId" {
            school = Some(index);
        } else if field == b"workplaceId" {
            work = Some(index);
        }
    }

    match (home, school, work) {
        (Some(home), Some(school), Some(work)) => Ok(ColumnIndices {
            home,
            school,
            work,
            max_index: home.max(school).max(work),
        }),
        _ => Err("missing one or more required columns: homeId, schoolId, workplaceId".into()),
    }
}

fn parse_row(line: &[u8], columns: ColumnIndices, stats: &mut FileStats) {
    for (index, field) in CsvFieldIter::new(line).enumerate() {
        if index == columns.home {
            if !field.is_empty() {
                update_category_len(&mut stats.home, field.len());
                match parse_home_seq(field) {
                    Some(value) => update_max(&mut stats.home.seq_max, value),
                    None => stats.home.malformed += 1,
                }
            }
        } else if index == columns.school {
            if !field.is_empty() {
                let school_stats = match classify_school(field) {
                    SchoolKind::Public => &mut stats.school_public,
                    SchoolKind::Private => &mut stats.school_private,
                };
                update_category_len(school_stats, field.len());
                match parse_school_seq(field) {
                    Some(value) => update_max(&mut school_stats.seq_max, value),
                    None => school_stats.malformed += 1,
                }
            }
        } else if index == columns.work {
            if !field.is_empty() {
                update_category_len(&mut stats.work, field.len());
                match parse_work_seq(field) {
                    Some(value) => update_max(&mut stats.work.seq_max, value),
                    None => stats.work.malformed += 1,
                }
            }
        }

        if index >= columns.max_index {
            break;
        }
    }
}

fn parse_home_seq(field: &[u8]) -> Option<u64> {
    if field.len() <= HOME_PREFIX_LEN {
        return None;
    }
    parse_decimal(&field[HOME_PREFIX_LEN..])
}

fn parse_school_seq(field: &[u8]) -> Option<u64> {
    match classify_school(field) {
        SchoolKind::Private => parse_decimal(&field[SCHOOL_PRIVATE_PREFIX_LEN..]),
        SchoolKind::Public => {
            if field.len() <= SCHOOL_PUBLIC_PREFIX_LEN {
                return None;
            }
            parse_decimal(&field[SCHOOL_PUBLIC_PREFIX_LEN..])
        }
    }
}

fn classify_school(field: &[u8]) -> SchoolKind {
    if field.len() >= SCHOOL_PRIVATE_PREFIX_LEN
        && field[5..SCHOOL_PRIVATE_PREFIX_LEN].eq_ignore_ascii_case(PRIVATE_SCHOOL_MARKER)
    {
        SchoolKind::Private
    } else {
        SchoolKind::Public
    }
}

fn parse_work_seq(field: &[u8]) -> Option<u64> {
    if field.len() <= WORK_PREFIX_LEN {
        return None;
    }
    parse_decimal(&field[WORK_PREFIX_LEN..])
}

fn parse_decimal(bytes: &[u8]) -> Option<u64> {
    if bytes.is_empty() {
        return None;
    }

    let mut value = 0u64;
    for &byte in bytes {
        if !byte.is_ascii_digit() {
            return None;
        }
        value = value.checked_mul(10)?.checked_add((byte - b'0') as u64)?;
    }
    Some(value)
}

fn update_max(slot: &mut Option<u64>, value: u64) {
    match slot {
        Some(current) if *current >= value => {}
        _ => *slot = Some(value),
    }
}

fn update_len_max(slot: &mut usize, value: usize) {
    if *slot < value {
        *slot = value;
    }
}

fn update_len_min(slot: &mut Option<usize>, value: usize) {
    match slot {
        Some(current) if *current <= value => {}
        _ => *slot = Some(value),
    }
}

fn update_category_len(stats: &mut CategoryStats, value: usize) {
    update_len_max(&mut stats.len_max, value);
    update_len_min(&mut stats.len_min, value);
}

fn merge_category_stats(global: &mut CategoryStats, file: CategoryStats) {
    if let Some(value) = file.seq_max {
        update_max(&mut global.seq_max, value);
    }
    update_len_max(&mut global.len_max, file.len_max);
    if let Some(value) = file.len_min {
        update_len_min(&mut global.len_min, value);
    }
    global.malformed += file.malformed;
}

fn merge_file_stats(global: &mut GlobalStats, file: FileStats) -> bool {
    let before = *global;

    merge_category_stats(&mut global.home, file.home);
    merge_category_stats(&mut global.school_public, file.school_public);
    merge_category_stats(&mut global.school_private, file.school_private);
    merge_category_stats(&mut global.work, file.work);

    before != *global
}

fn status_message(stats: &GlobalStats) -> String {
    format!(
        "Current maxima  home={} ({})  school_public={} ({})  school_private={} ({})  work={} ({})",
        display_max(stats.home.seq_max),
        display_len_range(&stats.home),
        display_max(stats.school_public.seq_max),
        display_len_range(&stats.school_public),
        display_max(stats.school_private.seq_max),
        display_len_range(&stats.school_private),
        display_max(stats.work.seq_max),
        display_len_range(&stats.work)
    )
}

fn display_max(value: Option<u64>) -> String {
    match value {
        Some(value) => value.to_string(),
        None => "-".to_string(),
    }
}

fn display_min_len(value: Option<usize>) -> String {
    match value {
        Some(value) => value.to_string(),
        None => "-".to_string(),
    }
}

fn display_len_range(stats: &CategoryStats) -> String {
    format!("len {}..{}", display_min_len(stats.len_min), stats.len_max)
}

fn print_category_summary(name: &str, stats: &CategoryStats) {
    println!(
        "  {name}: seq max = {}, field length min = {}, field length max = {}, malformed = {}",
        display_max(stats.seq_max),
        display_min_len(stats.len_min),
        stats.len_max,
        stats.malformed
    );
}

fn strip_utf8_bom(line: &[u8]) -> &[u8] {
    if line.starts_with(&[0xEF, 0xBB, 0xBF]) {
        &line[3..]
    } else {
        line
    }
}

fn trim_cr(line: &[u8]) -> &[u8] {
    if line.last() == Some(&b'\r') {
        &line[..line.len() - 1]
    } else {
        line
    }
}
