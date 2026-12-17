import type { ListenarrCatalogBook } from '@server/api/listenarr';
import { hasFiles } from '@server/api/listenarr';
import { MediaStatus } from '@server/constants/media';
import { getRepository } from '@server/datasource';
import { Book } from '@server/entity/Book';
import type { BookResult } from '@server/interfaces/api/bookInterfaces';
import bookLibrary from '@server/lib/books/library';
import { In } from 'typeorm';

const ENTITIES: Record<string, string> = {
  amp: '&',
  lt: '<',
  gt: '>',
  quot: '"',
  apos: "'",
  nbsp: ' ',
  rsquo: '’',
  lsquo: '‘',
  rdquo: '”',
  ldquo: '“',
  mdash: '—',
  ndash: '–',
  hellip: '…',
  eacute: 'é',
  trade: '™',
  reg: '®',
  copy: '©',
  bull: '•',
};

const decodeEntities = (text: string): string =>
  text.replace(
    /&(?:#(\d+)|#x([\da-f]+)|([a-z]+));/gi,
    (whole, dec, hex, name) => {
      if (name) {
        return ENTITIES[name.toLowerCase()] ?? whole;
      }
      const code = dec ? parseInt(dec, 10) : parseInt(hex, 16);
      return code > 0 && code <= 0x10ffff ? String.fromCodePoint(code) : '';
    }
  );

/** Audible's descriptions are HTML. Paragraphs stay paragraphs. */
export const toPlainText = (html?: string | null): string | undefined => {
  const text = decodeEntities(
    (html ?? '')
      .replace(/<\s*br\s*\/?>/gi, '\n')
      .replace(/<\/\s*(?:p|div|li|h\d)\s*>/gi, '\n\n')
      .replace(/<[^>]*>/g, '')
  )
    .replace(/[^\S\n]+/g, ' ')
    .replace(/ ?\n ?/g, '\n')
    .replace(/\n{3,}/g, '\n\n')
    .trim();

  return text || undefined;
};

const names = (items?: { name?: string | null }[] | null): string[] => [
  ...new Set(
    (items ?? []).map((item) => item.name?.trim() ?? '').filter((name) => name)
  ),
];

export const mapCatalogBook = (book: ListenarrCatalogBook): BookResult => {
  const date = (book.releaseDate ?? book.publishDate ?? '').slice(0, 10);

  return {
    asin: (book.asin ?? '').toUpperCase(),
    title: book.title ?? '',
    subtitle: book.subtitle || undefined,
    authors: names(book.authors),
    narrators: names(book.narrators),
    series: (book.series ?? [])
      .filter((series) => !!series.name)
      .map((series) => ({
        name: series.name as string,
        asin: series.asin || undefined,
        position: series.position || undefined,
      })),
    description: toPlainText(book.description),
    // Listenarr can also answer with the path of its own copy
    imageUrl: /^https:\/\//.test(book.imageUrl ?? '')
      ? (book.imageUrl as string)
      : undefined,
    releaseDate: /^\d{4}/.test(date) ? date : undefined,
    runtimeMinutes:
      book.lengthMinutes || book.runtimeLengthMin || book.runtimeMinutes
        ? Number(
            book.lengthMinutes || book.runtimeLengthMin || book.runtimeMinutes
          )
        : undefined,
    language: book.language || undefined,
    abridged: /\babridged\b/i.test(book.bookFormat ?? '') || undefined,
    status: MediaStatus.UNKNOWN,
  };
};

export const mapStoredBook = (book: Book): BookResult => ({
  asin: book.asin,
  title: book.title,
  subtitle: book.subtitle || undefined,
  authors: book.authors,
  narrators: book.narrators,
  series: book.series,
  description: book.description || undefined,
  imageUrl: book.imageUrl || undefined,
  releaseDate: book.releaseDate || undefined,
  runtimeMinutes: book.runtimeMinutes || undefined,
  language: book.language || undefined,
  status: book.status,
});

/**
 * Adds what is known about each book: whether it was requested, is on its way, or
 * is already there.
 */
export const addAvailability = async (
  books: BookResult[]
): Promise<BookResult[]> => {
  if (books.length === 0) {
    return books;
  }

  const [listenarrBooks, queue, audiobookshelf, stored] = await Promise.all([
    bookLibrary.getListenarrBooks(),
    bookLibrary.getQueue(),
    bookLibrary.getAudiobookshelf(),
    getRepository(Book).find({
      where: { asin: In(books.map((book) => book.asin)) },
    }),
  ]);

  return books.map((book) => {
    const result = { ...book };
    const known = stored.find((item) => item.asin === book.asin);
    const inListenarr = listenarrBooks?.get(book.asin);

    result.status = known?.status ?? MediaStatus.UNKNOWN;

    if (inListenarr && hasFiles(inListenarr)) {
      return {
        ...result,
        status: MediaStatus.AVAILABLE,
        foundIn: 'listenarr' as const,
      };
    }

    if (audiobookshelf?.findByAsin(book.asin)) {
      return {
        ...result,
        status: MediaStatus.AVAILABLE,
        foundIn: 'audiobookshelf' as const,
      };
    }

    // Somebody asked for this very recording, so a similar one is no answer
    const isWanted =
      result.status === MediaStatus.PENDING ||
      result.status === MediaStatus.PROCESSING;

    if (inListenarr) {
      const download = queue.find(
        (item) => item.audiobookId === inListenarr.id
      );

      if (download) {
        result.download = {
          status: download.status.toLowerCase(),
          progress: Math.round(
            Math.min(100, Math.max(0, download.progress || 0))
          ),
        };
      }

      if (!isWanted && inListenarr.monitored) {
        return { ...result, status: MediaStatus.PROCESSING };
      }
    }

    if (
      !isWanted &&
      result.status !== MediaStatus.AVAILABLE &&
      audiobookshelf?.findByTitle({
        ...book,
        series: book.series.map((series) => series.name),
      })
    ) {
      return {
        ...result,
        status: MediaStatus.AVAILABLE,
        foundIn: 'audiobookshelf' as const,
        similarCopyOnly: true,
      };
    }

    return result;
  });
};
