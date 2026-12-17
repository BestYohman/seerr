import type { AudiobookshelfItem } from '@server/api/audiobookshelf';
import AudiobookshelfAPI from '@server/api/audiobookshelf';
import type {
  ListenarrLibraryBook,
  ListenarrQueueItem,
} from '@server/api/listenarr';
import ListenarrAPI from '@server/api/listenarr';
import type { MatchableBook } from '@server/lib/books/matching';
import { authorKeys, titleKeys } from '@server/lib/books/matching';
import { getSettings } from '@server/lib/settings';
import logger from '@server/logger';

const LISTENARR_TTL = 30 * 1000;
const AUDIOBOOKSHELF_TTL = 5 * 60 * 1000;
// After a failure, pages do not wait for the same dead server again at once
const RETRY_AFTER = 30 * 1000;

interface Cached<T> {
  value?: T;
  loadedAt: number;
  failedAt: number;
  loading?: Promise<void>;
}

/** What Audiobookshelf has, ready for looking up by ASIN or by title. */
export class AudiobookshelfIndex {
  private byAsin = new Map<string, string>();
  private byTitle = new Map<string, { id: string; authors: Set<string> }[]>();

  public constructor(items: AudiobookshelfItem[]) {
    for (const item of items) {
      const metadata = item.media?.metadata;
      const asin = metadata?.asin?.trim().toUpperCase();

      if (asin) {
        this.byAsin.set(asin, item.id);
      }

      const authors = authorKeys(
        (metadata?.authorName ?? '').split(',').map((name) => name.trim())
      );
      const series = (metadata?.seriesName ?? '')
        .split(',')
        .map((name) => name.replace(/\s*#.*$/, '').trim())
        .filter((name) => !!name);

      for (const key of titleKeys({
        title: metadata?.title,
        subtitle: metadata?.subtitle,
        authors: [],
        series,
      })) {
        const entries = this.byTitle.get(key) ?? [];
        entries.push({ id: item.id, authors });
        this.byTitle.set(key, entries);
      }
    }
  }

  public findByAsin(asin: string): string | undefined {
    return this.byAsin.get(asin.toUpperCase());
  }

  public findByTitle(book: MatchableBook): string | undefined {
    const authors = authorKeys(book.authors);

    for (const key of titleKeys(book)) {
      const match = this.byTitle
        .get(key)
        ?.find((entry) => [...authors].some((key) => entry.authors.has(key)));

      if (match) {
        return match.id;
      }
    }

    return undefined;
  }
}

/**
 * Keeps what Listenarr and Audiobookshelf have for a short while, so that a page
 * full of search results does not ask them again for every book.
 */
class BookLibrary {
  private listenarrBooks: Cached<Map<string, ListenarrLibraryBook>> = {
    loadedAt: 0,
    failedAt: 0,
  };
  private listenarrQueue: Cached<ListenarrQueueItem[]> = {
    loadedAt: 0,
    failedAt: 0,
  };
  private audiobookshelfIndex: Cached<AudiobookshelfIndex> = {
    loadedAt: 0,
    failedAt: 0,
  };

  /** Forget everything, for changed settings. */
  public reset(): void {
    this.listenarrBooks = { loadedAt: 0, failedAt: 0 };
    this.listenarrQueue = { loadedAt: 0, failedAt: 0 };
    this.audiobookshelfIndex = { loadedAt: 0, failedAt: 0 };
  }

  public expireListenarr(): void {
    this.listenarrBooks.loadedAt = 0;
    this.listenarrBooks.failedAt = 0;
    this.listenarrQueue.loadedAt = 0;
    this.listenarrQueue.failedAt = 0;
  }

  /** By ASIN. Undefined when Listenarr is off or does not answer. */
  public async getListenarrBooks(
    fresh = false
  ): Promise<Map<string, ListenarrLibraryBook> | undefined> {
    const { listenarr } = getSettings().books;

    if (!listenarr.enabled) {
      return undefined;
    }

    return this.load(
      this.listenarrBooks,
      fresh ? 0 : LISTENARR_TTL,
      'Listenarr',
      async () => {
        const books = await new ListenarrAPI(listenarr).getLibrary();

        return new Map(
          books
            .filter((book) => !!book.asin)
            .map((book) => [(book.asin as string).toUpperCase(), book])
        );
      }
    );
  }

  public async getQueue(): Promise<ListenarrQueueItem[]> {
    const { listenarr } = getSettings().books;

    if (!listenarr.enabled) {
      return [];
    }

    return (
      (await this.load(this.listenarrQueue, LISTENARR_TTL, 'Listenarr', () =>
        new ListenarrAPI(listenarr).getQueue()
      )) ?? []
    );
  }

  /**
   * Undefined when Audiobookshelf is off or never answered. When it stopped
   * answering, the last known books are still better than none.
   */
  public async getAudiobookshelf(
    fresh = false
  ): Promise<AudiobookshelfIndex | undefined> {
    const { audiobookshelf } = getSettings().books;

    if (!audiobookshelf.enabled) {
      return undefined;
    }

    return (
      (await this.load(
        this.audiobookshelfIndex,
        fresh ? 0 : AUDIOBOOKSHELF_TTL,
        'Audiobookshelf',
        async () =>
          new AudiobookshelfIndex(
            await new AudiobookshelfAPI(audiobookshelf).getAudiobooks()
          )
      )) ?? this.audiobookshelfIndex.value
    );
  }

  public isAudiobookshelfFailing(): boolean {
    return (
      getSettings().books.audiobookshelf.enabled &&
      this.audiobookshelfIndex.failedAt > this.audiobookshelfIndex.loadedAt
    );
  }

  /** The value, or undefined when it could not be loaded just now. */
  private async load<T>(
    cached: Cached<T>,
    ttl: number,
    label: string,
    loader: () => Promise<T>
  ): Promise<T | undefined> {
    const now = Date.now();

    if (cached.value !== undefined && now - cached.loadedAt < ttl) {
      return cached.value;
    }

    if (ttl > 0 && now - cached.failedAt < RETRY_AFTER) {
      return undefined;
    }

    if (!cached.loading) {
      cached.loading = loader()
        .then((value) => {
          cached.value = value;
          cached.loadedAt = Date.now();
          cached.failedAt = 0;
        })
        .catch((e) => {
          cached.failedAt = Date.now();
          logger.warn(`Failed to read what ${label} has`, {
            label: 'Books',
            errorMessage: e.message,
          });
        })
        .finally(() => {
          cached.loading = undefined;
        });
    }

    await cached.loading;

    return cached.failedAt ? undefined : cached.value;
  }
}

const bookLibrary = new BookLibrary();

export default bookLibrary;
