# Seerr in Rust

The same Seerr, with audiobooks, as one Rust program: the server, the pages and, on Windows, the service. It uses Seerr's own settings.json, database (SQLite or PostgreSQL), sessions, translation files and API addresses, so it replaces the original without setting anything up again, and apps made for Seerr keep working.

The pages are made on the server as plain HTML, so they work with screen readers and without JavaScript. [assets/seerr.js](assets/seerr.js) only adds conveniences.

[PORTING.md](PORTING.md) lists every part of Seerr and how it was checked.

## Install

- **Windows:** `Seerr-Setup.exe` from the releases. It runs `seerr.exe` as a Windows service and updates an earlier installed version in place, keeping its settings and requests in `C:\ProgramData\Seerr`.
- **Docker:** the image is built from [Dockerfile](Dockerfile), with the same user, `/app/config` folder and port as the Node.js image, so the same volume works.

To go back to the Node.js version on Windows, remove this one in Settings > Apps (the settings stay) and run the older installer.

## Build and run

```sh
cargo run
```

It listens on port 5055 (`PORT`) and keeps its files in `./config` (`CONFIG_DIRECTORY`). With `DB_TYPE=postgres` it uses PostgreSQL, with Seerr's `DB_*` settings.

After changing the classes in a page, rebuild the styles with `tools/css.sh`. That needs Node.js and the project's modules; building the program does not.

## Tests

```sh
cargo test
```

With a PostgreSQL server, `SEERR_TEST_POSTGRES=1` and the `DB_*` settings pointing at an empty database also run the PostgreSQL test.
