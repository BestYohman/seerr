# Seerr with Audiobooks

This is a fork of [Seerr](https://github.com/seerr-team/seerr) that adds two things:

- **Audiobook requests.** People search the Audible catalog and request books. Approved requests go to [Listenarr](https://github.com/Listenarrs/Listenarr). With [Audiobookshelf](https://www.audiobookshelf.org) connected, books that are already there are marked. Both can be added during the first setup: Audiobookshelf with the media server, and Listenarr with Radarr and Sonarr. Later, Listenarr is under **Settings > Services**, and Audiobookshelf and the request rules are under **Settings > Audiobooks**.
- **Use with a screen reader.** Every control has a name, dialogs and page changes move the focus, and messages are spoken.

What is installed is the [Rust version](./rust): one program instead of Node.js, with pages made on the server that work without JavaScript. It starts in seconds, uses far less memory, and reads the same settings and database as the original, so apps made for Seerr keep working. The Node.js code is still here, unchanged, for reference.

## Install on Windows

1. Download [Seerr-Setup.exe](https://github.com/BestYohman/seerr/releases/latest/download/Seerr-Setup.exe) and run it. Windows warns about it because it is not signed: choose **More info**, then **Run anyway**.
2. Open http://localhost:5055 and follow the setup.

Seerr runs as a Windows service, so it starts with the computer and nobody has to be signed in. Docker is not needed. Settings and requests are in `C:\ProgramData\Seerr`. To update, choose **Update Seerr** in the Start menu. An installed Node.js version (1.0.x) is updated in place and keeps its settings and requests.

Connect programs on the same computer with `http://localhost` and their port.

## Install with Docker

Use [compose.books.yaml](./compose.books.yaml).

Both only update from this repository, never from the original project.

## Branches

The work is on the `main` branch. `develop` is an unchanged copy of the original.

---

<p align="center">
<img src="./public/logo_full.svg" alt="Seerr" style="margin: 20px 0;">
</p>
<p align="center">
<img src="https://github.com/seerr-team/seerr/actions/workflows/release.yml/badge.svg" alt="Seerr Release" />
<img src="https://github.com/seerr-team/seerr/actions/workflows/ci.yml/badge.svg" alt="Seerr CI">
<a href="https://scorecard.dev/viewer/?uri=github.com/seerr-team/seerr"><img src="https://img.shields.io/ossf-scorecard/github.com/seerr-team/seerr?label=openssf" alt="OpenSSF Scorecard"></a>
</p>
<p align="center">
<a href="https://discord.gg/seerr"><img src="https://img.shields.io/discord/783137440809746482" alt="Discord"></a>
<a href="https://hub.docker.com/r/seerr/seerr"><img src="https://img.shields.io/docker/pulls/seerr/seerr" alt="Docker pulls"></a>
<a href="https://translate.seerr.dev/engage/seerr/"><img src="https://translate.seerr.dev/widget/seerr/svg-badge.svg" alt="Translation status" /></a>
<a href="https://github.com/seerr-team/seerr/blob/develop/LICENSE"><img src="https://img.shields.io/github/license/seerr-team/seerr" alt="GitHub"></a>

**Seerr** is a free and open source software application for managing requests for your media library. It integrates with the media server of your choice: [Jellyfin](https://jellyfin.org), [Plex](https://plex.tv), and [Emby](https://emby.media/). In addition, it integrates with your existing services, such as **[Sonarr](https://sonarr.tv/)**, **[Radarr](https://radarr.video/)**.

## Current Features

- Full Jellyfin/Emby/Plex integration including authentication with user import & management.
- Support for **PostgreSQL** and **SQLite** databases.
- Supports Movies, Shows and Mixed Libraries.
- Ability to change email addresses for SMTP purposes.
- Easy integration with your existing services. Currently, Seerr supports Sonarr and Radarr. More to come!
- Jellyfin/Emby/Plex library scan, to keep track of the titles which are already available.
- Customizable request system, which allows users to request individual seasons or movies in a friendly, easy-to-use interface.
- Incredibly simple request management UI. Don't dig through the app to simply approve recent requests!
- Granular permission system.
- Support for various notification agents.
- Mobile-friendly design, for when you need to approve requests on the go!
- Support for watchlisting & blocklisting media.

With more features on the way! Check out our [issue tracker](/../../issues) to see the features which have already been requested.

## Getting Started

Check out our documentation for instructions on how to install and run Seerr:

https://docs.seerr.dev/getting-started/

## Preview

<img src="./public/preview.jpg" alt="Seerr application preview" />

## Migrating from Overseerr/Jellyseerr to Seerr

Read our [release announcement](https://docs.seerr.dev/blog/seerr-release) to learn what Seerr means for Jellyseerr and Overseerr users.

Please follow our [migration guide](https://docs.seerr.dev/migration-guide) for detailed instructions on migrating from Overseerr or Jellyseerr.

## Support

- Check out the [Seerr Documentation](https://docs.seerr.dev) before asking for help. Your question might already be in the docs!
- You can get support on [Discord](https://discord.gg/seerr).
- You can ask questions in the Help category of our [GitHub Discussions](/../../discussions).
- Bug reports and feature requests can be submitted via [GitHub Issues](/../../issues).

## API Documentation

You can access the API documentation from your local Seerr install at http://localhost:5055/api-docs

## Community

You can ask questions, share ideas, and more in [GitHub Discussions](/../../discussions).

If you would like to chat with other members of our growing community, [join the Seerr Discord server](https://discord.gg/seerr)!

Our [Code of Conduct](./CODE_OF_CONDUCT.md) applies to all Seerr community channels.

## Contributing

You can help improve Seerr too! Check out our [Contribution Guide](./CONTRIBUTING.md) to get started.

## Contributors ✨

[![Contributors](https://opencollective.com/seerr/contributors.svg?width=890)](https://opencollective.com/seerr/#backers)

[![Become a Backer](https://opencollective.com/seerr/backers.svg)](https://opencollective.com/seerr/#backers)
[![Become a Sponsor](https://opencollective.com/seerr/sponsors.svg)](https://opencollective.com/seerr/#sponsors)
