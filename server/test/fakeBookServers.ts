import type { AudiobookshelfItem } from '@server/api/audiobookshelf';
import type {
  ListenarrCatalogBook,
  ListenarrLibraryBook,
  ListenarrQueueItem,
} from '@server/api/listenarr';
import express from 'express';
import { omit } from 'lodash';
import type { Server } from 'node:http';
import type { AddressInfo } from 'node:net';

/**
 * Stand-ins for Listenarr and Audiobookshelf that answer the way the real ones
 * do for the calls Seerr makes.
 */
export class FakeListenarr {
  public catalog: ListenarrCatalogBook[] = [];
  public library: ListenarrLibraryBook[] = [];
  public queue: ListenarrQueueItem[] = [];
  public added: {
    metadata: Record<string, unknown>;
    [key: string]: unknown;
  }[] = [];
  public searchedFor: number[] = [];
  /** Answer adding a book with this error */
  public addError?: { status: number; message: string };
  /** Answer nothing but errors */
  public broken = false;
  public url = '';
  private server?: Server;

  public async start(port = 0): Promise<void> {
    const app = express();
    const api = express.Router();

    app.use(express.json());
    app.use((req, res, next) => {
      if (req.header('X-Api-Key') !== 'listenarr-key') {
        return res.status(401).json({ message: 'Unauthorized' });
      }
      if (this.broken) {
        return res.status(500).send('Internal server error');
      }
      next();
    });
    app.use('/api/v1', api);

    api.get('/search/audible', (req, res) => {
      const words = String(req.query.query).toLowerCase().split(/\s+/);
      const results = this.catalog.filter((book) => {
        const text = [
          book.title,
          book.subtitle,
          ...(book.authors ?? []).map((author) => author.name),
          ...(book.series ?? []).map((series) => series.name),
        ]
          .join(' ')
          .toLowerCase();
        return words.every((word) => text.includes(word));
      });
      return res.json({
        // search results have no description and another name for the length
        results: results.map((book) => ({
          ...omit(book, ['description', 'lengthMinutes']),
          runtimeLengthMin: book.lengthMinutes,
        })),
        totalResults: results.length,
        providerUnavailable: false,
      });
    });
    api.get('/search/audible/series/books/:asin', (req, res) =>
      res.json(
        this.catalog.filter((book) =>
          book.series?.some((series) => series.asin === req.params.asin)
        )
      )
    );
    api.get('/metadata/audible/:asin', (req, res) => {
      const book = this.catalog.find((item) => item.asin === req.params.asin);
      return book
        ? res.json(book)
        : res.status(404).send(`No metadata found for ASIN`);
    });
    api.get('/library', (_req, res) => res.json(this.library));
    api.get('/library/by-asin/:asin', (req, res) => {
      const book = this.library.find((item) => item.asin === req.params.asin);
      return book ? res.json(book) : res.sendStatus(404);
    });
    api.post('/library/add', (req, res) => {
      if (this.addError) {
        return res
          .status(this.addError.status)
          .json({ message: this.addError.message });
      }
      this.added.push(req.body);
      const audiobook: ListenarrLibraryBook = {
        id: this.library.length + 1,
        asin: req.body.metadata.asin,
        title: req.body.metadata.title,
        monitored: req.body.monitored,
        fileCount: 0,
      };
      this.library.push(audiobook);
      return res.json({
        message: 'Audiobook added to library successfully',
        audiobook,
      });
    });
    api.put('/library/:id', (req, res) => {
      const book = this.library.find(
        (item) => item.id === Number(req.params.id)
      );
      Object.assign(book ?? {}, req.body);
      return res.json({ message: 'ok', audiobook: book });
    });
    api.post('/download/search-and-download', (req, res) => {
      this.searchedFor.push(req.body.audiobookId);
      return res.json({ success: true, message: 'ok' });
    });
    api.get('/download/queue', (_req, res) =>
      res.json({ items: this.queue, clients: [] })
    );
    api.get('/qualityprofile', (_req, res) =>
      res.json([
        { id: 1, name: 'Any', isDefault: true },
        { id: 2, name: 'M4B first', isDefault: false },
      ])
    );
    api.get('/rootfolders', (_req, res) =>
      res.json([
        { id: 1, name: 'Audiobooks', path: 'F:\\Books', isDefault: true },
      ])
    );

    await new Promise<void>((resolve) => {
      this.server = app.listen(port, () => resolve());
    });
    this.url = `http://localhost:${
      (this.server?.address() as AddressInfo).port
    }`;
  }

  public stop(): void {
    this.server?.closeAllConnections();
    this.server?.close();
  }
}

export class FakeAudiobookshelf {
  public items: AudiobookshelfItem[] = [];
  public broken = false;
  public url = '';
  private server?: Server;

  public async start(): Promise<void> {
    const app = express();

    app.use((req, res, next) => {
      if (req.header('Authorization') !== 'Bearer audiobookshelf-key') {
        return res.sendStatus(401);
      }
      return this.broken ? res.sendStatus(500) : next();
    });
    app.get('/api/libraries', (_req, res) =>
      res.json({
        libraries: [
          { id: 'books', name: 'Audiobooks', mediaType: 'book' },
          { id: 'podcasts', name: 'Podcasts', mediaType: 'podcast' },
        ],
      })
    );
    app.get('/api/libraries/books/items', (_req, res) =>
      res.json({ results: this.items, total: this.items.length })
    );

    await new Promise<void>((resolve) => {
      this.server = app.listen(0, () => resolve());
    });
    this.url = `http://localhost:${
      (this.server?.address() as AddressInfo).port
    }`;
  }

  public stop(): void {
    this.server?.closeAllConnections();
    this.server?.close();
  }
}
