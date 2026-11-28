//! Scan a directory tree and create a SQLite database containing some basic
//! information about each file: File name, Directory path, Last Modified
//! timestamp, Size, SHA1 and MD5 hashes.

use std::collections::HashMap;
use std::fmt::Write as FmtWrite;
use std::fs;
use std::io::{Read, Write as IoWrite};
use std::path::{Path, PathBuf};
use std::time::SystemTime;

use chrono::{DateTime, Local};
use clap::Parser;
use gethostname::gethostname;
use md5::Md5;
use rayon::prelude::*;
use sha1::{Digest, Sha1};
use rusqlite::{params, Connection};
use walkdir::WalkDir;

const DB_VERSION: i64 = 1;
const APP_NAME: &str = env!("CARGO_PKG_NAME");
const APP_VERSION: &str = env!("CARGO_PKG_VERSION");

/// Command-line interface definition (private).
#[derive(Parser)]
#[command(
    version,
    about = "Scans a directory and creates a SQLite database containing basic \
             file information: name, path, last modified timestamp, size, SHA1 \
             and MD5 hashes."
)]
struct Cli {
    /// Directory path to scan for files (recursive).
    scandir: String,

    /// Title to identify the filelist; used in the output file name.
    title: String,

    /// Directory in which to create the output file (default: cwd).
    #[arg(short = 'o', long = "output-to")]
    outdir: Option<String>,

    /// Name of the output file to create.
    #[arg(short = 'n', long = "name")]
    outfilename: Option<String>,

    /// Allow an existing output file to be overwritten.
    #[arg(long = "force")]
    force: bool,

    /// Trim parent directory from scandir in output.
    #[arg(short = 't', long = "trim-parent")]
    trim_parent: bool,

    /// Do not create a log file.
    #[arg(long = "no-log")]
    no_log: bool,
}

/// Application options derived from command-line arguments.
#[derive(Debug)]
pub struct AppOptions {
    pub scandir: String,
    pub outdir: String,
    pub outfilename: Option<String>,
    pub do_overwrite: bool,
    /// Number of bytes to strip from the start of every dir_name.
    pub dirname_start: usize,
    pub title: String,
    pub log_path: PathBuf,
    pub no_log: bool,
}

/// Information collected for a single file.
#[derive(Debug)]
pub struct FileInfo {
    pub file_name: String,
    pub dir_name: String,
    pub dir_level: usize,
    pub sha1: String,
    pub md5: String,
    pub size: u64,
    pub mtime: String,
    pub err: String,
}

// ─── Public API ──────────────────────────────────────────────────────────────

/// Compute SHA1 and MD5 hashes for `path`.
///
/// Returns `(sha1_hex, md5_hex, error_message)`.  On success `error_message`
/// is empty; on failure the hash strings are empty.
pub fn get_hashes(path: &Path) -> (String, String, String) {
    const BUFFER_SIZE: usize = 256 * 1024;
    let mut sha1_hasher = Sha1::new();
    let mut md5_hasher = Md5::new();

    match fs::File::open(path) {
        Ok(mut file) => {
            let mut buf = vec![0u8; BUFFER_SIZE];
            loop {
                match file.read(&mut buf) {
                    Ok(0) => break,
                    Ok(n) => {
                        sha1_hasher.update(&buf[..n]);
                        md5_hasher.update(&buf[..n]);
                    }
                    Err(e) => return (String::new(), String::new(), e.to_string()),
                }
            }
            let sha1_bytes = sha1_hasher.finalize();
            let md5_bytes = md5_hasher.finalize();
            (to_hex_string(&sha1_bytes), to_hex_string(&md5_bytes), String::new())
        }
        Err(e) => (String::new(), String::new(), e.to_string()),
    }
}

/// Collect metadata for a single file.
pub fn get_file_info(file_name: &str, opts: &AppOptions) -> FileInfo {
    let path = Path::new(file_name);

    let dir_name_full = path
        .parent()
        .map(|p| p.to_string_lossy().into_owned())
        .unwrap_or_default();

    let dir_name = if opts.dirname_start > 0 {
        dir_name_full
            .get(opts.dirname_start..)
            .unwrap_or("")
            .to_string()
    } else {
        dir_name_full
    };

    let file_name_only = path
        .file_name()
        .map(|n| n.to_string_lossy().into_owned())
        .unwrap_or_default();

    let mut size = 0u64;
    let mut mtime = String::new();
    let mut sha1 = String::new();
    let mut md5 = String::new();
    let mut err = String::new();
    let mut dir_level = 0usize;

    match fs::symlink_metadata(path) {
        Ok(meta) => {
            if meta.file_type().is_symlink() {
                err = "(link)".to_string();
            } else if is_fifo(&meta) {
                err = "(named pipe)".to_string();
            }

            if err.is_empty() {
                size = meta.len();
                mtime = format_mtime(meta.modified().ok());

                if size == 0 {
                    err = "(empty file)".to_string();
                } else {
                    let (s, m, e) = get_hashes(path);
                    sha1 = s;
                    md5 = m;
                    err = e;
                }

                dir_level = dir_name
                    .chars()
                    .filter(|&c| c == std::path::MAIN_SEPARATOR)
                    .count();
            }
        }
        Err(e) => {
            err = e.to_string();
        }
    }

    FileInfo {
        file_name: file_name_only,
        dir_name,
        dir_level,
        sha1,
        md5,
        size,
        mtime,
        err,
    }
}

/// Expand a leading `~` to the user's home directory (like Python's `expanduser`).
fn expand_user(path: &str) -> PathBuf {
    if path == "~" || path.starts_with("~/") {
        if let Some(home) = std::env::var_os("HOME") {
            return PathBuf::from(home).join(path[1..].trim_start_matches('/'));
        }
    }
    PathBuf::from(path)
}

/// Parse and validate command-line arguments, returning [`AppOptions`].
///
/// Returns `Err(message)` for any validation failure (e.g. path not found,
/// output file already exists).  The caller is responsible for printing the
/// message to stderr and exiting.
pub fn get_opts(args: &[&str]) -> Result<AppOptions, String> {
    let cli = Cli::try_parse_from(std::iter::once("mkfilelist").chain(args.iter().copied()))
        .map_err(|e| e.to_string())?;

    // Validate scan directory.
    let expanded = expand_user(&cli.scandir);
    if !expanded.exists() {
        return Err(format!("Path not found (scandir): {}", cli.scandir));
    }
    let scandir = expanded
        .canonicalize()
        .map_err(|e| format!("Cannot resolve path (scandir): {}: {}", cli.scandir, e))?
        .to_string_lossy()
        .into_owned();

    // Resolve base output directory.
    let base_outdir = if let Some(ref d) = cli.outdir {
        if !Path::new(d).exists() {
            return Err(format!("Path not found (outdir): {}", d));
        }
        d.clone()
    } else {
        std::env::current_dir()
            .map_err(|e| e.to_string())?
            .to_string_lossy()
            .into_owned()
    };

    // Calculate how many bytes to strip from dir_name when --trim-parent is set.
    let dirname_start = if cli.trim_parent {
        Path::new(&scandir)
            .parent()
            .map(|p| p.to_string_lossy().len() + 1)
            .unwrap_or(0)
    } else {
        0
    };

    let title = cli.title.replace(' ', "_");

    // Handle explicit output filename.
    let (outdir, outfilename) = if let Some(ref name) = cli.outfilename {
        let path = Path::new(name);
        let file_part = path
            .file_name()
            .map(|n| n.to_string_lossy().into_owned())
            .unwrap_or_else(|| name.clone());
        let dir_part = path
            .parent()
            .filter(|p| !p.as_os_str().is_empty())
            .map(|p| p.to_string_lossy().into_owned());

        let effective_outdir = if let Some(ref dn) = dir_part {
            if cli.outdir.is_some() {
                return Err(
                    "Do not use outdir (-o, --output-to) when including the \
                     directory in outfilename (--name)."
                        .to_string(),
                );
            }
            dn.clone()
        } else {
            base_outdir.clone()
        };

        let check_fn = Path::new(&effective_outdir).join(&file_part);
        if check_fn.exists() && !cli.force {
            return Err(format!(
                "Output file already exists: {}",
                check_fn.display()
            ));
        }

        (effective_outdir, Some(file_part))
    } else {
        (base_outdir, None)
    };

    let log_path = Path::new(&outdir).join("mkfilelist.log");

    Ok(AppOptions {
        scandir,
        outdir,
        outfilename,
        do_overwrite: cli.force,
        dirname_start,
        title,
        log_path,
        no_log: cli.no_log,
    })
}

/// Determine the output file path, removing any existing file when
/// `opts.do_overwrite` is `true`.
pub fn get_output_file_path(
    opts: &AppOptions,
    run_dt: &DateTime<Local>,
) -> Result<PathBuf, String> {
    let name = match &opts.outfilename {
        Some(fn_) => fn_.clone(),
        None => format!(
            "FileListDb-{}-{}.sqlite",
            opts.title,
            run_dt.format("%Y%m%d_%H%M%S")
        ),
    };

    let outfile = Path::new(&opts.outdir).join(&name);

    if outfile.exists() {
        if opts.do_overwrite {
            fs::remove_file(&outfile).map_err(|e| e.to_string())?;
        } else {
            return Err(format!(
                "Cannot replace existing output file: {}",
                outfile.display()
            ));
        }
    }

    Ok(outfile)
}

/// Return `(fraction_complete, display_string)`.
///
/// - Returns `"(?)"` when `total < 1` or `completed < 1` with `total >= 1` → `"0%"`
/// - Caps at `"99.9%"` to avoid displaying 100% before the run is finished.
pub fn get_percent_complete(completed: u64, total: u64) -> (f64, String) {
    if total < 1 {
        return (0.0, "(?)".to_string());
    }
    if completed < 1 {
        return (0.0, "0%".to_string());
    }
    let pct = completed as f64 / total as f64;
    if pct > 0.999 {
        return (pct, "99.9%".to_string());
    }
    (pct, format!("{:.1}%", pct * 100.0))
}

/// Return the estimated finish time as an `"HH:MM:SS"` string.
///
/// Returns `"(?)"` when `pct_complete` is zero (no progress yet).
pub fn get_est_finish(pct_complete: f64, start_dt: &DateTime<Local>) -> String {
    if pct_complete == 0.0 {
        return "(?)".to_string();
    }
    let now = Local::now();
    let elapsed_nanos = (now - *start_dt).num_nanoseconds().unwrap_or(0);
    let est_nanos = (elapsed_nanos as f64 / pct_complete) as i64;
    let est_done = *start_dt + chrono::Duration::nanoseconds(est_nanos);
    est_done.format("%H:%M:%S").to_string()
}

/// Walk `opts.scandir` and return `(file_paths, total_size_bytes, has_warnings)`.
pub fn get_scan_results(opts: &AppOptions) -> (Vec<String>, u64, bool) {
    let mut filelist = Vec::new();
    let mut total_size = 0u64;
    let mut has_warnings = false;

    for entry in WalkDir::new(&opts.scandir) {
        match entry {
            Ok(e) if e.file_type().is_file() => {
                let size = e.metadata().map(|m| m.len()).unwrap_or(0);
                filelist.push(e.path().to_string_lossy().into_owned());
                total_size += size;
            }
            Ok(_) => {}
            Err(_) => {
                has_warnings = true;
            }
        }
    }

    (filelist, total_size, has_warnings)
}

/// Format a number with commas as thousands separators.
fn format_commas(n: u64) -> String {
    let s = n.to_string();
    let bytes = s.as_bytes();
    let mut result = String::new();
    let start = bytes.len() % 3;
    if start > 0 {
        result.push_str(&s[..start]);
    }
    for chunk in bytes[start..].chunks(3) {
        if !result.is_empty() {
            result.push(',');
        }
        result.push_str(std::str::from_utf8(chunk).unwrap());
    }
    result
}


/// Scan a directory and write a SQLite database.  Returns 0 on success, 1 on
/// error.
pub fn run(args: &[&str]) -> i32 {
    let run_dt: DateTime<Local> = Local::now();

    let opts = match get_opts(args) {
        Ok(o) => o,
        Err(e) => {
            eprintln!("\n{}\n", e);
            return 1;
        }
    };

    let log_path: Option<PathBuf> = if opts.no_log {
        None
    } else {
        Some(opts.log_path.clone())
    };

    println!("\n{} (version {})\n", APP_NAME, APP_VERSION);
    write_log(
        &log_path,
        &format!("START {} (version {})", APP_NAME, APP_VERSION),
    );

    write_log(&log_path, &format!("SCAN '{}'", opts.scandir));
    println!("Scanning '{}'.\n", opts.scandir);

    let (mut filelist, total_size, has_warnings) = get_scan_results(&opts);

    write_log(&log_path, &format!("Total size: {}", format_commas(total_size)));
    println!("  {}", format_commas(total_size));

    println!("Preparing list of files.");
    filelist.sort();

    if filelist.is_empty() {
        write_log(&log_path, "No files found.");
        println!("\nNo files found in '{}'.\n", opts.scandir);
        return 0;
    }

    let outfile = match get_output_file_path(&opts, &run_dt) {
        Ok(p) => p,
        Err(e) => {
            eprintln!("\n{}\n", e);
            return 1;
        }
    };

    println!("Writing '{}'.", outfile.display());
    write_log(&log_path, &format!("Writing '{}'", outfile.display()));

    let mut conn = match Connection::open(&outfile) {
        Ok(c) => c,
        Err(e) => {
            eprintln!("Error opening database: {}", e);
            return 1;
        }
    };

    if let Err(e) = create_tables_and_views(&conn) {
        eprintln!("Error creating tables: {}", e);
        return 1;
    }

    let tx = match conn.transaction() {
        Ok(t) => t,
        Err(e) => {
            eprintln!("Error starting transaction: {}", e);
            return 1;
        }
    };

    let host = gethostname().to_string_lossy().into_owned();
    let created = run_dt.format("%Y-%m-%d %H:%M:%S").to_string();

    if let Err(e) = tx.execute(
        "INSERT INTO db_info VALUES(?, ?, ?, ?, ?, ?, ?, ?, ?)",
        params![
            created,
            host,
            opts.scandir,
            opts.title,
            "",
            std::path::MAIN_SEPARATOR.to_string(),
            DB_VERSION,
            APP_NAME,
            format!("{} (rs)", APP_VERSION),
        ],
    ) {
        eprintln!("Error inserting db_info: {}", e);
        return 1;
    }

    let n_files = filelist.len();
    let mut dirs: HashMap<String, i64> = HashMap::new();
    let mut dir_id = 0i64;
    let mut completed_size = 0u64;

    //  Set start_dt here so initial scan time is not included when
    //  calculating the estimated finish time.
    let start_dt: DateTime<Local> = Local::now();

    // Hashing (SHA1 + MD5) is CPU-bound, so compute FileInfo for a batch of
    // files across a thread pool, then insert the batch into SQLite
    // sequentially (the single writer connection doesn't support concurrent
    // writers).
    let batch_size = std::thread::available_parallelism()
        .map(|n| n.get())
        .unwrap_or(1)
        .saturating_mul(4)
        .max(1);

    const PROGRESS_INTERVAL: i64 = 100;
    const LARGE_FILE_THRESHOLD: u64 = 10 * 1024 * 1024; // 10 MB

    let stdout = std::io::stdout();
    let mut out = stdout.lock();

    let mut idx = 0usize;
    for chunk in filelist.chunks(batch_size) {
        let infos: Vec<FileInfo> = chunk
            .par_iter()
            .map(|filename| get_file_info(filename, &opts))
            .collect();

        for (filename, fileinfo) in chunk.iter().zip(infos.into_iter()) {
            let lst_idx = (idx + 1) as i64;

            // Throttle progress output: first file, every N files, large files, and the last file.
            if lst_idx == 1
                || lst_idx % PROGRESS_INTERVAL == 0
                || fileinfo.size > LARGE_FILE_THRESHOLD
                || lst_idx as usize == n_files
            {
                let (pct, pct_str) = get_percent_complete(completed_size, total_size);
                let est = format!("estimated finish at {}", get_est_finish(pct, &start_dt));
                let _ = writeln!(
                    out,
                    "[ File {} of {} ({}) - {} ]\n{}",
                    lst_idx, n_files, pct_str, est, filename
                );
            }

            completed_size += fileinfo.size;

            if !dirs.contains_key(&fileinfo.dir_name) {
                dir_id += 1;
                dirs.insert(fileinfo.dir_name.clone(), dir_id);
                let mut dir_stmt = match tx.prepare_cached("INSERT INTO directories VALUES (?, ?)") {
                    Ok(s) => s,
                    Err(e) => {
                        eprintln!("Error preparing directory insert: {}", e);
                        return 1;
                    }
                };
                if let Err(e) = dir_stmt.execute(params![dir_id, fileinfo.dir_name]) {
                    eprintln!("Error inserting directory: {}", e);
                    return 1;
                }
            }

            let current_dir_id = dirs[&fileinfo.dir_name];
            let mut file_stmt = match tx.prepare_cached(
                "INSERT INTO files VALUES (?, ?, ?, ?, ?, ?, ?, ?, ?)",
            ) {
                Ok(s) => s,
                Err(e) => {
                    eprintln!("Error preparing file insert: {}", e);
                    return 1;
                }
            };
            if let Err(e) = file_stmt.execute(params![
                lst_idx,
                fileinfo.sha1,
                fileinfo.md5,
                fileinfo.file_name,
                fileinfo.size as i64,
                fileinfo.mtime,
                fileinfo.dir_level as i64,
                current_dir_id,
                fileinfo.err,
            ]) {
                eprintln!("Error inserting file: {}", e);
                return 1;
            }

            idx += 1;
        }
    }
    drop(out);

    let finished = Local::now().format("%Y-%m-%d %H:%M:%S").to_string();
    if let Err(e) = tx.execute(
        "UPDATE db_info SET finished = ?1 WHERE created = ?2",
        params![finished, created],
    ) {
        eprintln!("Error updating db_info: {}", e);
        return 1;
    }

    if let Err(e) = tx.commit() {
        eprintln!("Error committing transaction: {}", e);
        return 1;
    }

    let now = Local::now();
    let run_time = now - run_dt;
    let total_secs = run_time.num_seconds();
    let run_time_str = format!(
        "{:02}:{:02}:{:02}",
        total_secs / 3600,
        (total_secs % 3600) / 60,
        total_secs % 60
    );
    let msg = format!(
        "Finished at {} (100%): {} files, {} bytes. Run time {}",
        now.format("%H:%M:%S"),
        n_files,
        format_commas(completed_size),
        run_time_str,
    );
    write_log(&log_path, &msg);
    println!("\n{}\n", msg);

    println!("Data written to '{}'.\n", outfile.display());

    if has_warnings {
        if let Some(ref lp) = log_path {
            println!("WARNINGS written to '{}'.", lp.display());
        }
    }

    0
}

// ─── Private helpers ─────────────────────────────────────────────────────────

fn to_hex_string(bytes: &[u8]) -> String {
    let mut s = String::with_capacity(bytes.len() * 2);
    for b in bytes {
        let _ = write!(s, "{:02x}", b);
    }
    s
}

fn format_mtime(time: Option<SystemTime>) -> String {
    time.map(|t| {
        let dt: DateTime<Local> = t.into();
        dt.format("%Y-%m-%d %H:%M:%S").to_string()
    })
    .unwrap_or_default()
}

fn write_log(log_path: &Option<PathBuf>, message: &str) {
    if let Some(path) = log_path {
        if let Ok(mut file) = fs::OpenOptions::new().create(true).append(true).open(path) {
            let now = Local::now();
            let _ = writeln!(file, "[{}]: {}", now.format("%Y-%m-%dT%H:%M:%S"), message);
        }
    }
}

fn create_tables_and_views(conn: &Connection) -> rusqlite::Result<()> {
    conn.execute_batch(
        "
        CREATE TABLE db_info (
            created TEXT PRIMARY KEY,
            host TEXT,
            scandir TEXT,
            title TEXT,
            finished TEXT,
            host_path_sep TEXT,
            db_version INTEGER,
            app_name TEXT,
            app_version TEXT
        );

        CREATE TABLE directories (
            id INTEGER PRIMARY KEY,
            dir_name TEXT
        );

        CREATE TABLE files (
            id INTEGER PRIMARY KEY,
            sha1 TEXT,
            md5 TEXT,
            file_name TEXT,
            file_size INTEGER,
            last_modified TEXT,
            dir_level INTEGER,
            dir_id INTEGER,
            error TEXT
        );

        CREATE VIEW view_filelist AS
            SELECT
                a.id,
                a.sha1,
                a.md5,
                a.file_name,
                a.file_size,
                a.last_modified,
                a.dir_level,
                a.dir_id,
                b.dir_name,
                a.error
            FROM files a
            JOIN directories b
            ON a.dir_id = b.id;
        ",
    )?;
    Ok(())
}

#[cfg(unix)]
fn is_fifo(meta: &fs::Metadata) -> bool {
    use std::os::unix::fs::FileTypeExt;
    meta.file_type().is_fifo()
}

#[cfg(not(unix))]
fn is_fifo(_meta: &fs::Metadata) -> bool {
    false
}
