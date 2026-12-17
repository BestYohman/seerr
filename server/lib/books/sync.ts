import { hasFiles } from '@server/api/listenarr';
import { MediaStatus } from '@server/constants/media';
import { getRepository } from '@server/datasource';
import { Book } from '@server/entity/Book';
import bookLibrary from '@server/lib/books/library';
import { completeRequests, releaseBook } from '@server/lib/books/requests';
import { getSettings } from '@server/lib/settings';
import logger from '@server/logger';

/**
 * Notices when requested books arrive in Listenarr or Audiobookshelf, and when
 * books that were there are gone.
 */
class BookSync {
  public running = false;

  public async run(): Promise<void> {
    const settings = getSettings().books;

    if (this.running || !settings.listenarr.enabled) {
      return;
    }
    this.running = true;

    try {
      const books = await getRepository(Book).find();

      if (books.length === 0) {
        return;
      }

      const [listenarrBooks, audiobookshelf] = await Promise.all([
        bookLibrary.getListenarrBooks(true),
        bookLibrary.getAudiobookshelf(true),
      ]);
      // A book is only gone when everything that could have it says so
      const sawEverything =
        !!listenarrBooks &&
        (!settings.audiobookshelf.enabled ||
          (!!audiobookshelf && !bookLibrary.isAudiobookshelfFailing()));

      for (const book of books) {
        const inListenarr = listenarrBooks?.get(book.asin);
        const audiobookshelfId = audiobookshelf?.findByAsin(book.asin);
        const similarId = audiobookshelf?.findByTitle({
          ...book,
          series: book.series.map((series) => series.name),
        });
        const isThere =
          (!!inListenarr && hasFiles(inListenarr)) || !!audiobookshelfId;

        if (isThere || similarId) {
          book.audiobookshelfId = audiobookshelfId ?? similarId ?? null;
          book.listenarrId = inListenarr?.id ?? book.listenarrId;

          // A similar copy that was already there when somebody asked for this
          // recording is not what they are waiting for
          await this.complete(book, isThere);
        } else if (book.status === MediaStatus.AVAILABLE && sawEverything) {
          book.status = MediaStatus.DELETED;
          book.audiobookshelfId = null;
          await getRepository(Book).save(book);
          logger.info('A book is no longer available', {
            label: 'Books',
            title: book.title,
            asin: book.asin,
          });
        } else if (
          book.status === MediaStatus.PENDING ||
          book.status === MediaStatus.PROCESSING
        ) {
          await releaseBook(book);
        }
      }
    } catch (e) {
      logger.error('Failed to update the status of requested books', {
        label: 'Books',
        errorMessage: e.message,
      });
    } finally {
      this.running = false;
    }
  }

  private async complete(book: Book, isThisRecording: boolean) {
    if (!isThisRecording) {
      const waiting = await getRepository(Book).findOne({
        where: { id: book.id },
        relations: { requests: true },
      });

      if (waiting?.requests?.some((request) => request.anotherRecording)) {
        return;
      }
    }

    const wasAvailable = book.status === MediaStatus.AVAILABLE;
    book.status = MediaStatus.AVAILABLE;
    await getRepository(Book).save(book);

    if (!wasAvailable) {
      logger.info('A requested book is now available', {
        label: 'Books',
        title: book.title,
        asin: book.asin,
      });
    }
    await completeRequests(book);
  }
}

const bookSync = new BookSync();

export default bookSync;
