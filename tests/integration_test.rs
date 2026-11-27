//! Integration tests.

use std::fs;
use std::path::{Path, PathBuf};

use rusqlite::Connection;
use tempfile::TempDir;

use mkfilelist::{get_file_info, get_hashes, get_opts, get_percent_complete, run, AppOptions};

// ─── Fixtures ────────────────────────────────────────────────────────────────

/// Known binary content and its expected hash digests.
const TEST_BYTES: &[u8] = b"sometextturnedintobytes";
const SHA1_RESULT: &str = "aac734c0bd8710dcc14b3d6b0b38b5b58a62ca33";
const MD5_RESULT: &str = "c8c0a87f8d62fd6e0c342c40c90a7fb5";

/// Creates a temporary directory containing a single test file with known
/// content and returns `(TempDir, PathBuf_to_file)`.
fn test_file_fixture() -> (TempDir, PathBuf) {
    let dir = TempDir::new().unwrap();
    let file = dir.path().join("test_file_1.data");
    fs::write(&file, TEST_BYTES).unwrap();
    (dir, file)
}

/// Creates a temporary directory tree:
///
/// ```text
/// root/
///   file'1.data   (b"11")
///   a/
///     file2a1.data  (b"21")
///     file2a2.data  (b"22")
///   b/
///     file2b1.data  (b"23")
///     file2b2.data  (b"24")
/// ```
///
/// Returns `(TempDir, PathBuf_to_root)`.  Keep the `TempDir` value alive for
/// the duration of the test so the directory is not deleted early.
fn tmpdir_with_files() -> (TempDir, PathBuf) {
    let dir = TempDir::new().unwrap();
    let root = dir.path().to_path_buf();

    // File with a single-quote in the name.
    fs::write(root.join("file'1.data"), b"11").unwrap();

    let a = root.join("dir_alpha");
    fs::create_dir(&a).unwrap();
    fs::write(a.join("file2a1.data"), b"21").unwrap();
    fs::write(a.join("file2a2.data"), b"22").unwrap();

    let b = root.join("dir_beta");
    fs::create_dir(&b).unwrap();
    fs::write(b.join("file2b1.data"), b"23").unwrap();
    fs::write(b.join("file2b2.data"), b"24").unwrap();

    let c = root.join("dir_c").join("dir_c_lev_1").join("dir_c_lev_2").join("dir_c_lev_3");
    fs::create_dir_all(&c).unwrap();
    fs::write(c.join("file2b1.data"), b"25").unwrap();
    fs::write(c.join("file2b2.data"), b"26").unwrap();

    (dir, root)
}

/// Find the single `.sqlite` file inside `dir`, panicking if none is found.
fn find_sqlite(dir: &Path) -> PathBuf {
    fs::read_dir(dir)
        .unwrap()
        .filter_map(|e| e.ok())
        .find(|e| {
            e.path()
                .extension()
                .map(|x| x == "sqlite")
                .unwrap_or(false)
        })
        .expect("No .sqlite file found in output directory")
        .path()
}

// ─── Tests ───────────────────────────────────────────────────────────────────

/// Mirrors `test_get_hashes`.
#[test]
fn test_get_hashes() {
    let (_dir, file) = test_file_fixture();
    let (sha1, md5, err) = get_hashes(&file);
    assert_eq!(sha1, SHA1_RESULT);
    assert_eq!(md5, MD5_RESULT);
    assert_eq!(err, "");
}

/// Mirrors `test_get_file_info`.
#[test]
fn test_get_file_info() {
    let (dir, file) = test_file_fixture();

    let opts = AppOptions {
        scandir: dir.path().to_string_lossy().into_owned(),
        outdir: String::new(),
        outfilename: None,
        do_overwrite: false,
        dirname_start: 0,
        title: "TITLE".to_string(),
        log_path: dir.path().join("test.log"),
        no_log: true,
    };

    let info = get_file_info(file.to_str().unwrap(), &opts);
    assert_eq!(info.file_name, file.file_name().unwrap().to_str().unwrap());
    assert_eq!(info.dir_name, file.parent().unwrap().to_str().unwrap());
    assert_eq!(info.sha1, SHA1_RESULT);
    assert_eq!(info.md5, MD5_RESULT);
}

/// Mirrors `test_get_args` — verifies that `get_opts` correctly parses the two
/// required positional arguments.
#[test]
fn test_get_args() {
    let dir = TempDir::new().unwrap();
    let scandir = dir.path().to_str().unwrap().to_string();
    let opts = get_opts(&[scandir.as_str(), "TITLE"]).unwrap();
    assert_eq!(opts.scandir, scandir);
    assert_eq!(opts.title, "TITLE");
}

/// Mirrors `test_path_not_found`.
#[test]
fn test_path_not_found() {
    let result = get_opts(&["badpath", "TITLE"]);
    let err = result.expect_err("should fail for non-existent path");
    assert!(err.contains("Path not found"), "unexpected error: {}", err);
}

/// Mirrors `test_get_opts`.
#[test]
fn test_get_opts() {
    let dir = TempDir::new().unwrap();
    let scandir = dir.path().to_str().unwrap().to_string();
    let opts = get_opts(&[scandir.as_str(), "TITLE", "--name", "TestFileList.sqlite"]).unwrap();
    assert_eq!(opts.scandir, scandir);
    assert_eq!(opts.dirname_start, 0);
    assert!(!opts.do_overwrite);
    let outfilename = opts.outfilename.unwrap();
    assert_eq!(
        Path::new(&outfilename).file_name().unwrap().to_str().unwrap(),
        "TestFileList.sqlite"
    );
}

/// Mirrors `test_file_info_from_args_w_trim_parent`.
#[test]
fn test_file_info_from_args_w_trim_parent() {
    let (dir, file) = test_file_fixture();
    let scandir = dir.path().to_str().unwrap().to_string();

    let opts = get_opts(&[scandir.as_str(), "TITLE", "--trim-parent"]).unwrap();
    let info = get_file_info(file.to_str().unwrap(), &opts);

    // With --trim-parent the dir_name should be only the leaf name of the
    // test file's parent directory, not the full path.
    assert_eq!(
        info.dir_name,
        dir.path().file_name().unwrap().to_str().unwrap(),
        "dir_name should be the parent directory's name only"
    );
    assert_eq!(info.file_name, file.file_name().unwrap().to_str().unwrap());
    assert_eq!(info.sha1, SHA1_RESULT);
    assert_eq!(info.md5, MD5_RESULT);
}

/// Mirrors `test_main_runs` — empty scan directory, no files to list.
#[test]
fn test_main_runs() {
    let base = TempDir::new().unwrap();
    let scandir = base.path().join("scanme");
    fs::create_dir(&scandir).unwrap();
    let scandir_str = scandir.to_str().unwrap().to_string();
    // Use --no-log so no log file is written to cwd.
    assert_eq!(run(&[scandir_str.as_str(), "TITLE", "--no-log"]), 0);
}

/// Mirrors `test_output_dir_arg`.
#[test]
fn test_output_dir_arg() {
    let base = TempDir::new().unwrap();
    let scandir = base.path().join("scanme");
    fs::create_dir(&scandir).unwrap();
    let scandir_str = scandir.to_str().unwrap().to_string();

    let outdir = base.path().join("outhere");
    fs::create_dir(&outdir).unwrap();
    let outdir_str = outdir.to_str().unwrap().to_string();

    let opts = get_opts(&[scandir_str.as_str(), "TITLE", "--output-to", outdir_str.as_str()])
        .unwrap();
    assert_eq!(opts.outdir, outdir_str);

    let opts = get_opts(&[scandir_str.as_str(), "TITLE", "-o", outdir_str.as_str()]).unwrap();
    assert_eq!(opts.outdir, outdir_str);
}

/// Mirrors `test_creates_sqlite_db`.
#[test]
fn test_creates_sqlite_db() {
    let (_scan_keep, scan_dir) = tmpdir_with_files();
    let out_dir = TempDir::new().unwrap();

    let scandir_str = scan_dir.to_str().unwrap().to_string();
    let outdir_arg = format!("--output-to={}", out_dir.path().to_str().unwrap());

    let result = run(&[scandir_str.as_str(), "test_creates_sqlite_db", outdir_arg.as_str()]);
    assert_eq!(result, 0);

    let sqlite_files: Vec<_> = fs::read_dir(out_dir.path())
        .unwrap()
        .filter_map(|e| e.ok())
        .filter(|e| {
            e.path()
                .extension()
                .map(|x| x == "sqlite")
                .unwrap_or(false)
        })
        .collect();
    assert!(!sqlite_files.is_empty(), "Should create a .sqlite file in the output directory.");
    assert!(
        out_dir.path().join("mkfilelist.log").exists(),
        "Should make a log file."
    );
}

/// Restores the original working directory when dropped.
struct CwdGuard(PathBuf);

impl Drop for CwdGuard {
    fn drop(&mut self) {
        let _ = std::env::set_current_dir(&self.0);
    }
}

/// Mirrors `test_w_trim_parent_option`.
#[test]
fn test_w_trim_parent_option() {
    let (_scan_keep, root) = tmpdir_with_files();
    let out_dir = TempDir::new().unwrap();

    let run_dir = root.join("dir_c");
    let scan_dir = "dir_c_lev_1";
    let outdir_arg = format!("--output-to={}", out_dir.path().to_str().unwrap());

    let result = {
        let _guard = CwdGuard(std::env::current_dir().unwrap());
        std::env::set_current_dir(&run_dir).unwrap();
        run(&[
            scan_dir,
            "test_w_trim_parent_option",
            outdir_arg.as_str(),
            "-t",
            "--no-log",
        ])
    };
    assert_eq!(result, 0);

    let sqlite_files: Vec<_> = fs::read_dir(out_dir.path())
        .unwrap()
        .filter_map(|e| e.ok())
        .filter(|e| {
            e.path()
                .extension()
                .map(|x| x == "sqlite")
                .unwrap_or(false)
        })
        .collect();
    assert_eq!(
        sqlite_files.len(),
        1,
        "Should create one .sqlite file in the output directory."
    );
    assert!(
        !out_dir.path().join("mkfilelist.log").exists(),
        "Should not make a log file given '--no-log'."
    );

    let con = Connection::open(sqlite_files[0].path()).unwrap();
    let dir_name: String = con
        .query_row("SELECT dir_name FROM directories", [], |row| row.get(0))
        .unwrap();
    // Parent path should be trimmed from dir_name.
    assert_eq!(dir_name, "dir_c_lev_1/dir_c_lev_2/dir_c_lev_3");
}

/// Mirrors `test_get_pct_complete`.
#[test]
fn test_get_pct_complete() {
    let (pct, s) = get_percent_complete(0, 0);
    assert_eq!(pct, 0.0);
    assert_eq!(s, "(?)");

    let (pct, s) = get_percent_complete(1, 0);
    assert_eq!(pct, 0.0);
    assert_eq!(s, "(?)");

    let (pct, s) = get_percent_complete(0, 1);
    assert_eq!(pct, 0.0);
    assert_eq!(s, "0%");

    let (pct, s) = get_percent_complete(100, 200);
    assert_eq!(pct, 0.5);
    assert_eq!(s, "50.0%");

    let (pct, s) = get_percent_complete(200, 200);
    assert_eq!(pct, 1.0);
    assert_eq!(s, "99.9%", "Should not display over 99.9%.");
}

/// Mirrors `test_specify_output_filename`.
#[test]
fn test_specify_output_filename() {
    let (_scan_keep, scan_dir) = tmpdir_with_files();
    let out_dir = TempDir::new().unwrap();

    let scandir_str = scan_dir.to_str().unwrap().to_string();
    let outdir_arg = format!("--output-to={}", out_dir.path().to_str().unwrap());

    let args = [
        scandir_str.as_str(),
        "test_specify_output_filename",
        outdir_arg.as_str(),
        "-t",
        "--name=TestFilelist.sqlite",
    ];

    // First run should succeed.
    assert_eq!(run(&args), 0);

    let sqlite_files: Vec<_> = fs::read_dir(out_dir.path())
        .unwrap()
        .filter_map(|e| e.ok())
        .filter(|e| {
            e.path()
                .extension()
                .map(|x| x == "sqlite")
                .unwrap_or(false)
        })
        .collect();
    assert_eq!(sqlite_files.len(), 1, "Should create one .sqlite file.");
    assert_eq!(
        sqlite_files[0].path().file_name().unwrap().to_str().unwrap(),
        "TestFilelist.sqlite",
        "Should use the specified file name."
    );

    // Second run should fail because the output file already exists.
    assert_ne!(run(&args), 0, "Should fail when output file already exists.");

    // With --force it should overwrite and succeed.
    let force_args = [
        scandir_str.as_str(),
        "test_specify_output_filename",
        outdir_arg.as_str(),
        "-t",
        "--name=TestFilelist.sqlite",
        "--force",
    ];
    assert_eq!(run(&force_args), 0, "Should succeed replacing the previous output file.");
}

/// Mirrors `test_schema_db_info`.
#[test]
fn test_schema_db_info() {
    let (_scan_keep, scan_dir) = tmpdir_with_files();
    let out_dir = TempDir::new().unwrap();

    let scandir_str = scan_dir.to_str().unwrap().to_string();
    let outdir_arg = format!("--output-to={}", out_dir.path().to_str().unwrap());

    run(&[scandir_str.as_str(), "TITLE", outdir_arg.as_str(), "--no-log"]);

    let dbfile = find_sqlite(out_dir.path());
    let conn = Connection::open(&dbfile).unwrap();

    let mut stmt = conn.prepare("PRAGMA table_info(db_info)").unwrap();
    let columns: Vec<(String, String, bool)> = stmt
        .query_map([], |row| {
            Ok((
                row.get::<_, String>(1)?,   // name
                row.get::<_, String>(2)?,   // type
                row.get::<_, i64>(5)? != 0, // pk
            ))
        })
        .unwrap()
        .map(|r| r.unwrap())
        .collect();

    let expected = vec![
        ("created".to_string(), "TEXT".to_string(), true),
        ("host".to_string(), "TEXT".to_string(), false),
        ("scandir".to_string(), "TEXT".to_string(), false),
        ("title".to_string(), "TEXT".to_string(), false),
        ("finished".to_string(), "TEXT".to_string(), false),
        ("host_path_sep".to_string(), "TEXT".to_string(), false),
        ("db_version".to_string(), "INTEGER".to_string(), false),
        ("app_name".to_string(), "TEXT".to_string(), false),
        ("app_version".to_string(), "TEXT".to_string(), false),
    ];
    assert_eq!(columns, expected);
}

/// Mirrors `test_schema_directories`.
#[test]
fn test_schema_directories() {
    let (_scan_keep, scan_dir) = tmpdir_with_files();
    let out_dir = TempDir::new().unwrap();

    let scandir_str = scan_dir.to_str().unwrap().to_string();
    let outdir_arg = format!("--output-to={}", out_dir.path().to_str().unwrap());

    run(&[scandir_str.as_str(), "TITLE", outdir_arg.as_str(), "--no-log"]);

    let dbfile = find_sqlite(out_dir.path());
    let conn = Connection::open(&dbfile).unwrap();

    let mut stmt = conn.prepare("PRAGMA table_info(directories)").unwrap();
    let columns: Vec<(String, String, bool)> = stmt
        .query_map([], |row| {
            Ok((
                row.get::<_, String>(1)?,
                row.get::<_, String>(2)?,
                row.get::<_, i64>(5)? != 0,
            ))
        })
        .unwrap()
        .map(|r| r.unwrap())
        .collect();

    let expected = vec![
        ("id".to_string(), "INTEGER".to_string(), true),
        ("dir_name".to_string(), "TEXT".to_string(), false),
    ];
    assert_eq!(columns, expected);
}

/// Mirrors `test_schema_files`.
#[test]
fn test_schema_files() {
    let (_scan_keep, scan_dir) = tmpdir_with_files();
    let out_dir = TempDir::new().unwrap();

    let scandir_str = scan_dir.to_str().unwrap().to_string();
    let outdir_arg = format!("--output-to={}", out_dir.path().to_str().unwrap());

    run(&[scandir_str.as_str(), "TITLE", outdir_arg.as_str(), "--no-log"]);

    let dbfile = find_sqlite(out_dir.path());
    let conn = Connection::open(&dbfile).unwrap();

    let mut stmt = conn.prepare("PRAGMA table_info(files)").unwrap();
    let columns: Vec<(String, String, bool)> = stmt
        .query_map([], |row| {
            Ok((
                row.get::<_, String>(1)?,
                row.get::<_, String>(2)?,
                row.get::<_, i64>(5)? != 0,
            ))
        })
        .unwrap()
        .map(|r| r.unwrap())
        .collect();

    let expected = vec![
        ("id".to_string(), "INTEGER".to_string(), true),
        ("sha1".to_string(), "TEXT".to_string(), false),
        ("md5".to_string(), "TEXT".to_string(), false),
        ("file_name".to_string(), "TEXT".to_string(), false),
        ("file_size".to_string(), "INTEGER".to_string(), false),
        ("last_modified".to_string(), "TEXT".to_string(), false),
        ("dir_level".to_string(), "INTEGER".to_string(), false),
        ("dir_id".to_string(), "INTEGER".to_string(), false),
        ("error".to_string(), "TEXT".to_string(), false),
    ];
    assert_eq!(columns, expected);
}
