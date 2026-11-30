# mkfldb - Make Filelist Database

This is a Rust implementation of the `mkfilelist` tool in the [filelist-tools](https://github.com/wmelvin/filelist-tools) project.

`mkfldb` recursively scans a directory tree and writes a SQLite database with basic information about each file: name, directory, last-modified timestamp, size, and SHA1 and MD5 hashes.


## Building

```
cargo build --release
```

The executable is created at `target/release/mkfldb`.


## Usage

```
mkfldb [OPTIONS] <SCANDIR> <TITLE>
```

| Argument / Option | Description |
|---|---|
| `SCANDIR` | Directory to scan (recursive). A leading `~` is expanded to the home directory. |
| `TITLE` | Title to identify the file list. Used in the default output file name; spaces are replaced with underscores. |
| `-o`, `--output-to <DIR>` | Directory in which to create the output file (default: current directory). |
| `-n`, `--name <FILE>` | Name of the output file. May include a directory, in which case `-o` must not be used. |
| `--force` | Allow an existing output file to be overwritten. |
| `-t`, `--trim-parent` | Remove the parent of `SCANDIR` from the directory names stored in the database. |
| `--no-log` | Do not create a log file. |
| `-h`, `--help` | Show help. |
| `-V`, `--version` | Show the version. |

Examples:

```
# Creates ./FileListDb-Photos-<YYYYMMDD_HHMMSS>.sqlite
mkfldb ~/Pictures Photos

# Write to a specific directory, with an explicit file name
mkfldb /data/projects Projects -o /data/lists -n projects.sqlite --force

# Store directory names relative to the parent of the scanned directory
mkfldb /data/projects Projects --trim-parent
```


## Operation

1. The scan directory is resolved to an absolute path and all regular files beneath it are listed, sorted by path. If no files are found, no database is created.
2. For each file, the size, last-modified time, and SHA1 and MD5 hashes are collected. Hashing is done in parallel across available CPU cores; results are written to the database in sorted order.
3. Progress is shown on the console: the first file, every 100th file, files larger than 10 MB, and the last file, along with percent complete and an estimated finish time.
4. All rows are written in a single transaction. The `finished` time in `db_info` is set at the end of the run.

Notes on specific kinds of files:

- Empty files are recorded with size 0, no hashes, and `(empty file)` in the `error` column.
- Symbolic links and named pipes are recorded with `(link)` or `(named pipe)` in the `error` column, with no size or hashes.
- Files that cannot be read are recorded with the system error message in the `error` column.

### Output file

By default the database is named `FileListDb-<TITLE>-<YYYYMMDD_HHMMSS>.sqlite` and is created in the current directory (or the directory given by `-o`). Without `--force`, an existing file named with `--name` is never replaced, and the run stops with an error.

### Log file

Unless `--no-log` is used, run messages (start, scan, output file, and finish summary) are appended to `mkfldb.log` in the output directory.

### Database contents

| Table / View | Description |
|---|---|
| `db_info` | One row describing the run: `created`, `host`, `scandir`, `title`, `finished`, `host_path_sep`, `db_version`, `app_name`, `app_version`. |
| `directories` | Unique directory names (`id`, `dir_name`). |
| `files` | One row per file: `id`, `sha1`, `md5`, `file_name`, `file_size`, `last_modified`, `dir_level`, `dir_id`, `error`. |
| `view_filelist` | Joins `files` and `directories`, adding `dir_name` to each file row. |

Example query using the [sqlite3](https://sqlite.org/cli.html) command-line shell:

```
sqlite3 FileListDb-Photos-20260101_120000.sqlite \
  "SELECT dir_name, file_name, file_size FROM view_filelist ORDER BY file_size DESC LIMIT 10;"
```

Finding files with identical content:

```sql
SELECT sha1, COUNT(*) AS n
FROM files
WHERE sha1 <> ''
GROUP BY sha1
HAVING n > 1;
```


## Exit status

`0` on success (including when no files are found); `1` on an invalid argument, a path that is not found, an existing output file, or a database error.


## Contributions

This is an independently maintained personal project. Bug reports and feedback are welcome, but code contributions are by invitation only.

---
