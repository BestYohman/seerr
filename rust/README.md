# Seerr in Rust

The same Seerr, with audiobooks, as one Rust program: the server, the pages and, on Windows, the service. It uses Seerr's own settings.json, database, sessions, translation files and API addresses, so it can replace the original without setting anything up again, and apps made for Seerr keep working.

The pages are made on the server as plain HTML, so they work with screen readers and without JavaScript. [assets/seerr.js](assets/seerr.js) only adds conveniences.

This is being moved over in stages. [PORTING.md](PORTING.md) lists every part of Seerr and what is done.

## Build and run

```sh
cargo run
```

It listens on port 5055 (`PORT`) and keeps its files in `./config` (`CONFIG_DIRECTORY`).

After changing the classes in a page, rebuild the styles with `tools/css.sh`. That needs Node.js and the project's modules; building the program does not.

## Tests

```sh
cargo test
```
