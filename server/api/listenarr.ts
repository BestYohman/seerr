import ExternalAPI from '@server/api/externalapi';
import type { ListenarrSettings } from '@server/lib/settings';
import axios from 'axios';

// Listenarr looks up every author while it adds a book, so adding can take a lot
// longer than a normal request.
const ADD_TIMEOUT = 90000;
const DEFAULT_TIMEOUT = 30000;

export interface ListenarrNamed {
  asin?: string | null;
  name?: string | null;
}

export interface ListenarrCatalogSeries extends ListenarrNamed {
  position?: string | null;
}

/**
 * A book from the Audible catalog. Search results and the details of one book
 * share this shape, apart from the names of the running time fields.
 */
export interface ListenarrCatalogBook {
  asin?: string | null;
  title?: string | null;
  subtitle?: string | null;
  authors?: ListenarrNamed[] | null;
  narrators?: ListenarrNamed[] | null;
  series?: ListenarrCatalogSeries[] | null;
  genres?: ListenarrNamed[] | null;
  publisher?: string | null;
  description?: string | null;
  imageUrl?: string | null;
  lengthMinutes?: number | null;
  runtimeLengthMin?: number | null;
  runtimeMinutes?: number | null;
  language?: string | null;
  releaseDate?: string | null;
  publishDate?: string | null;
  bookFormat?: string | null;
  explicit?: boolean | null;
  isbn?: string | null;
  region?: string | null;
}

export interface ListenarrLibraryBook {
  id: number;
  title?: string | null;
  asin?: string | null;
  authors?: string[] | null;
  monitored?: boolean;
  filePath?: string | null;
  fileCount?: number;
  files?: unknown[] | null;
  status?: string;
}

export interface ListenarrQueueItem {
  id: string;
  title: string;
  status: string;
  progress: number;
  eta?: number | null;
  audiobookId?: number | null;
}

export interface ListenarrQualityProfile {
  id: number;
  name: string;
  isDefault?: boolean;
}

export interface ListenarrRootFolder {
  id: number;
  name?: string;
  path: string;
  isDefault?: boolean;
}

export interface AddBookOptions {
  qualityProfileId?: number;
  rootFolder?: string;
  searchNow: boolean;
}

/** Audible lists "unabridged" far more often, and it contains "abridged". */
const isAbridged = (format?: string | null): boolean =>
  /\babridged\b/i.test(format ?? '');

const names = (items?: ListenarrNamed[] | null): string[] =>
  (items ?? []).map((item) => item.name ?? '').filter((name) => !!name);

export const hasFiles = (book: ListenarrLibraryBook): boolean =>
  (book.fileCount ?? 0) > 0 ||
  (book.files?.length ?? 0) > 0 ||
  !!book.filePath?.trim();

class ListenarrAPI extends ExternalAPI {
  private region: string;

  constructor(settings: Pick<ListenarrSettings, 'url' | 'apiKey' | 'region'>) {
    super(
      `${settings.url.replace(/\/+$/, '')}/api/v1`,
      {},
      {
        headers: { 'X-Api-Key': settings.apiKey },
        timeout: DEFAULT_TIMEOUT,
      }
    );
    this.region = settings.region || 'us';
  }

  public async search(query: string): Promise<ListenarrCatalogBook[]> {
    try {
      const { data } = await this.axios.get<{
        results?: ListenarrCatalogBook[] | null;
      }>('/search/audible', { params: { query, region: this.region } });

      return data.results ?? [];
    } catch (e) {
      // Listenarr answers 404 when nothing matched
      if (axios.isAxiosError(e) && e.response?.status === 404) {
        return [];
      }
      throw e;
    }
  }

  public async getCatalogBook(
    asin: string
  ): Promise<ListenarrCatalogBook | null> {
    try {
      const { data } = await this.axios.get<ListenarrCatalogBook>(
        `/metadata/audible/${encodeURIComponent(asin)}`,
        { params: { region: this.region } }
      );

      return data;
    } catch (e) {
      if (axios.isAxiosError(e) && e.response?.status === 404) {
        return null;
      }
      throw e;
    }
  }

  public async getSeriesBooks(
    seriesAsin: string
  ): Promise<ListenarrCatalogBook[]> {
    try {
      const { data } = await this.axios.get<ListenarrCatalogBook[]>(
        `/search/audible/series/books/${encodeURIComponent(seriesAsin)}`,
        { params: { region: this.region } }
      );

      return Array.isArray(data) ? data : [];
    } catch (e) {
      if (axios.isAxiosError(e) && e.response?.status === 404) {
        return [];
      }
      throw e;
    }
  }

  public async getLibrary(): Promise<ListenarrLibraryBook[]> {
    const { data } = await this.axios.get<ListenarrLibraryBook[]>('/library');

    if (!Array.isArray(data)) {
      throw new Error('Listenarr did not answer with a list of books.');
    }

    return data;
  }

  public async getLibraryBookByAsin(
    asin: string
  ): Promise<ListenarrLibraryBook | null> {
    try {
      const { data } = await this.axios.get<ListenarrLibraryBook>(
        `/library/by-asin/${encodeURIComponent(asin)}`
      );

      return data;
    } catch (e) {
      if (axios.isAxiosError(e) && e.response?.status === 404) {
        return null;
      }
      throw e;
    }
  }

  public async getQueue(): Promise<ListenarrQueueItem[]> {
    const { data } = await this.axios.get<{ items?: ListenarrQueueItem[] }>(
      '/download/queue'
    );

    return data.items ?? [];
  }

  public async getQualityProfiles(): Promise<ListenarrQualityProfile[]> {
    const { data } =
      await this.axios.get<ListenarrQualityProfile[]>('/qualityprofile');

    if (!Array.isArray(data)) {
      throw new Error('Listenarr did not answer with its quality profiles.');
    }

    return data;
  }

  public async getRootFolders(): Promise<ListenarrRootFolder[]> {
    const { data } =
      await this.axios.get<ListenarrRootFolder[]>('/rootfolders');

    if (!Array.isArray(data)) {
      throw new Error('Listenarr did not answer with its folders.');
    }

    return data;
  }

  /**
   * Makes sure Listenarr has the book and is looking for it, and returns
   * Listenarr's copy of it.
   */
  public async addBook(
    book: ListenarrCatalogBook,
    options: AddBookOptions
  ): Promise<ListenarrLibraryBook> {
    const asin = book.asin as string;
    const existing = await this.getLibraryBookByAsin(asin);

    if (existing) {
      return this.resumeBook(existing, options);
    }

    try {
      const { data } = await this.axios.post<{
        audiobook: ListenarrLibraryBook;
      }>(
        '/library/add',
        {
          metadata: this.toMetadata(book),
          monitored: true,
          qualityProfileId: options.qualityProfileId,
          autoSearch: options.searchNow,
          destinationRoot: options.rootFolder || undefined,
        },
        { timeout: ADD_TIMEOUT }
      );

      return data.audiobook;
    } catch (e) {
      // The book can be there after all: added meanwhile, or added by this very
      // call when only the answer got lost
      const added = await this.getLibraryBookByAsin(asin).catch(() => null);

      if (added) {
        return this.resumeBook(added, options);
      }
      throw e;
    }
  }

  private async resumeBook(
    book: ListenarrLibraryBook,
    options: AddBookOptions
  ): Promise<ListenarrLibraryBook> {
    if (hasFiles(book)) {
      return book;
    }

    if (!book.monitored) {
      await this.axios.put(`/library/${book.id}`, { monitored: true });
    }

    if (options.searchNow) {
      // The search can take minutes and its outcome shows up in the queue, so
      // nothing waits for it here
      this.axios
        .post(
          '/download/search-and-download',
          { audiobookId: book.id },
          { timeout: ADD_TIMEOUT }
        )
        .catch(() => undefined);
    }

    return { ...book, monitored: true };
  }

  private toMetadata(book: ListenarrCatalogBook): Record<string, unknown> {
    const date = (book.releaseDate ?? book.publishDate ?? '').slice(0, 10);
    const year = date.match(/^\d{4}/)?.[0];
    const series = (book.series ?? []).filter((item) => !!item.name);
    const primary = series[0];

    return {
      asin: book.asin,
      source: 'Audible',
      region: book.region || this.region,
      title: book.title,
      subtitle: book.subtitle ?? undefined,
      authors: names(book.authors),
      narrators: names(book.narrators),
      genres: names(book.genres),
      publisher: book.publisher ?? undefined,
      description: book.description ?? undefined,
      language: book.language ?? undefined,
      isbn: book.isbn ? [book.isbn] : [],
      imageUrl: book.imageUrl ?? undefined,
      runtime: book.lengthMinutes || undefined,
      publishYear: year,
      publishedDate: /^\d{4}-\d{2}-\d{2}$/.test(date) ? date : undefined,
      abridged: isAbridged(book.bookFormat),
      explicit: book.explicit ?? false,
      series: primary?.name ?? undefined,
      seriesNumber: primary?.position ?? undefined,
      seriesAsin: primary?.asin ?? undefined,
      seriesMemberships: series.map((item, index) => ({
        seriesName: item.name,
        seriesNumber: item.position ?? undefined,
        seriesAsin: item.asin ?? undefined,
        isPrimary: index === 0,
        sortOrder: index,
      })),
    };
  }
}

export default ListenarrAPI;
