import type { ListenarrCatalogBook } from '@server/api/listenarr';
import ListenarrAPI, { hasFiles } from '@server/api/listenarr';
import { MediaRequestStatus, MediaStatus } from '@server/constants/media';
import { getRepository } from '@server/datasource';
import { Book } from '@server/entity/Book';
import { BookRequest } from '@server/entity/BookRequest';
import type Media from '@server/entity/Media';
import type { MediaRequest } from '@server/entity/MediaRequest';
import { User } from '@server/entity/User';
import type {
  BookQuotaResponse,
  BookRequestBody,
} from '@server/interfaces/api/bookInterfaces';
import { addAvailability, mapCatalogBook } from '@server/lib/books/catalog';
import bookLibrary from '@server/lib/books/library';
import notificationManager, { Notification } from '@server/lib/notifications';
import { Permission } from '@server/lib/permissions';
import { getSettings } from '@server/lib/settings';
import logger from '@server/logger';
import AsyncLock from '@server/utils/asyncLock';
import axios from 'axios';
import { truncate } from 'lodash';
import { In, MoreThan, Not } from 'typeorm';

export class BookRequestError extends Error {
  public constructor(
    message: string,
    public readonly status: number
  ) {
    super(message);
  }
}

const ACTIVE = [MediaRequestStatus.PENDING, MediaRequestStatus.APPROVED];

// One request at a time per user, for the limit, and per book
const userLock = new AsyncLock();
const bookLock = new AsyncLock();

export const canRequestBooks = (user: User): boolean =>
  user.hasPermission([Permission.REQUEST, Permission.REQUEST_BOOK], {
    type: 'or',
  });

export const canManageRequests = (user?: User): boolean =>
  !!user?.hasPermission(Permission.MANAGE_REQUESTS);

const sendNotification = (
  type: Notification,
  request: BookRequest,
  book: Book
): void => {
  const events: Partial<
    Record<Notification, { event: string; notifyAdmin: boolean }>
  > = {
    [Notification.MEDIA_PENDING]: {
      event: 'New Audiobook Request',
      notifyAdmin: true,
    },
    [Notification.MEDIA_APPROVED]: {
      event: 'Audiobook Request Approved',
      notifyAdmin: false,
    },
    [Notification.MEDIA_AUTO_APPROVED]: {
      event: 'Audiobook Request Automatically Approved',
      notifyAdmin: true,
    },
    [Notification.MEDIA_DECLINED]: {
      event: 'Audiobook Request Declined',
      notifyAdmin: false,
    },
    [Notification.MEDIA_AVAILABLE]: {
      event: 'Audiobook Now Available',
      notifyAdmin: false,
    },
    [Notification.MEDIA_FAILED]: {
      event: 'Audiobook Request Failed',
      notifyAdmin: true,
    },
  };
  const { event, notifyAdmin } = events[type] ?? {
    event: 'Audiobook Request',
    notifyAdmin: true,
  };
  const year = book.releaseDate?.slice(0, 4);

  notificationManager.sendNotification(type, {
    event,
    notifyAdmin,
    notifySystem: true,
    notifyUser: notifyAdmin ? undefined : request.requestedBy,
    subject: `${book.title}${year ? ` (${year})` : ''}`,
    message: truncate(book.description ?? '', {
      length: 500,
      separator: /\s/,
      omission: '…',
    }),
    image: book.imageUrl ?? undefined,
    extra: [
      ...(book.authors.length
        ? [{ name: 'Author', value: book.authors.join(', ') }]
        : []),
      ...(book.narrators.length
        ? [{ name: 'Narrator', value: book.narrators.join(', ') }]
        : []),
    ],
    // The agents describe and link a title by these, so books get a stand-in:
    // the link becomes /book/<asin>
    media: {
      mediaType: 'book',
      tmdbId: book.asin,
      status: book.status,
      status4k: MediaStatus.UNKNOWN,
    } as unknown as Media,
    request: {
      id: request.id,
      is4k: false,
      requestedBy: request.requestedBy,
      modifiedBy: request.modifiedBy ?? undefined,
    } as unknown as MediaRequest,
  });
};

export const getBookQuota = async (user: User): Promise<BookQuotaResponse> => {
  const { quota } = getSettings().books;
  const limit = user.hasPermission(
    [Permission.MANAGE_USERS, Permission.MANAGE_REQUESTS],
    { type: 'or' }
  )
    ? 0
    : quota.quotaLimit;
  const since = new Date();
  since.setDate(since.getDate() - quota.quotaDays);

  const used = limit
    ? await getRepository(BookRequest).count({
        where: {
          requestedBy: { id: user.id },
          status: Not(MediaRequestStatus.DECLINED),
          ...(quota.quotaDays ? { createdAt: MoreThan(since) } : {}),
        },
      })
    : 0;

  return {
    days: quota.quotaDays,
    limit,
    used,
    remaining: limit ? Math.max(0, limit - used) : undefined,
    restricted: limit > 0 && used >= limit,
  };
};

const getListenarr = (): ListenarrAPI => {
  const { listenarr } = getSettings().books;

  if (!listenarr.enabled) {
    throw new BookRequestError('Audiobook requests are turned off.', 503);
  }

  return new ListenarrAPI(listenarr);
};

const readCatalog = async (asin: string): Promise<ListenarrCatalogBook> => {
  let book: ListenarrCatalogBook | null;

  try {
    book = await getListenarr().getCatalogBook(asin);
  } catch (e) {
    if (e instanceof BookRequestError) {
      throw e;
    }
    logger.error('Failed to look up a book', {
      label: 'Books',
      asin,
      errorMessage: e.message,
    });
    throw new BookRequestError(
      'Listenarr is not answering. Try again in a few minutes.',
      503
    );
  }

  if (!book?.asin || !book.title) {
    throw new BookRequestError('This book was not found.', 404);
  }

  return book;
};

/** The message to show for a request Listenarr did not take. */
const describeFailure = (e: unknown): string => {
  if (axios.isAxiosError(e)) {
    const message = (e.response?.data as { message?: unknown } | undefined)
      ?.message;

    if (typeof message === 'string' && message) {
      return message;
    }
    if (e.response?.status === 401 || e.response?.status === 403) {
      return 'Listenarr did not accept the API key.';
    }
    if (!e.response) {
      return 'Listenarr did not answer.';
    }
  }

  return e instanceof Error ? e.message : 'Something went wrong.';
};

/** Sets an approved request's book as available and tells who asked for it. */
export const completeRequests = async (book: Book): Promise<void> => {
  const requestRepository = getRepository(BookRequest);
  const requests = await requestRepository.find({
    where: {
      book: { id: book.id },
      status: In([...ACTIVE, MediaRequestStatus.FAILED]),
    },
  });

  for (const request of requests) {
    request.status = MediaRequestStatus.COMPLETED;
    request.failureReason = null;
    await requestRepository.save(request);
    sendNotification(Notification.MEDIA_AVAILABLE, request, book);
  }
};

/** Hands an approved request to Listenarr. Never throws. */
export const sendToListenarr = async (requestId: number): Promise<void> => {
  const requestRepository = getRepository(BookRequest);
  const request = await requestRepository.findOne({ where: { id: requestId } });

  if (!request || request.status !== MediaRequestStatus.APPROVED) {
    return;
  }

  const bookRepository = getRepository(Book);
  const { book } = request;

  try {
    const { listenarr } = getSettings().books;
    const added = await getListenarr().addBook(await readCatalog(book.asin), {
      qualityProfileId: listenarr.qualityProfileId,
      rootFolder: listenarr.rootFolder,
      searchNow: listenarr.searchNow,
    });

    bookLibrary.expireListenarr();
    book.listenarrId = added.id;
    book.status = hasFiles(added)
      ? MediaStatus.AVAILABLE
      : MediaStatus.PROCESSING;
    await bookRepository.save(book);

    logger.info('Sent a book to Listenarr', {
      label: 'Books',
      requestId: request.id,
      title: book.title,
      asin: book.asin,
    });

    if (book.status === MediaStatus.AVAILABLE) {
      await completeRequests(book);
    }
  } catch (e) {
    const failureReason = describeFailure(e);

    logger.error('Failed to send a book to Listenarr', {
      label: 'Books',
      requestId: request.id,
      title: book.title,
      asin: book.asin,
      errorMessage: failureReason,
    });

    // It may have been declined or deleted while Listenarr was busy
    const { affected } = await requestRepository.update(
      { id: request.id, status: MediaRequestStatus.APPROVED },
      { status: MediaRequestStatus.FAILED, failureReason }
    );

    if (affected !== 0) {
      await resetUnwantedBook(book);
      sendNotification(Notification.MEDIA_FAILED, request, book);
    }
  }
};

/** Without a live request, a book that is not there is up for requesting again. */
const resetUnwantedBook = async (book: Book): Promise<void> => {
  const active = await getRepository(BookRequest).count({
    where: { book: { id: book.id }, status: In(ACTIVE) },
  });

  if (
    active === 0 &&
    (book.status === MediaStatus.PENDING ||
      book.status === MediaStatus.PROCESSING)
  ) {
    book.status = MediaStatus.UNKNOWN;
    await getRepository(Book).save(book);
  }
};

/** For books whose requests went away with the user who made them. */
export const releaseBook = (book: Book): Promise<void> =>
  bookLock.dispatch(book.asin, async () => {
    const current = await getRepository(Book).findOne({
      where: { id: book.id },
    });

    if (current) {
      await resetUnwantedBook(current);
    }
  });

const sending = new Set<Promise<void>>();

/** Adding a book can take Listenarr a while, so nobody waits for it. */
const inBackground = (requestId: number): void => {
  const promise = sendToListenarr(requestId)
    .catch((e) => {
      logger.error('Failed to handle an approved book request', {
        label: 'Books',
        requestId,
        errorMessage: e.message,
      });
    })
    .finally(() => sending.delete(promise));

  sending.add(promise);
};

/** Resolves once everything on its way to Listenarr got there. */
export const allSent = async (): Promise<void> => {
  await Promise.all(sending);
};

const createRequest = async (
  body: BookRequestBody,
  user: User,
  requestUser: User
): Promise<BookRequest> => {
  const bookRepository = getRepository(Book);
  const requestRepository = getRepository(BookRequest);

  if (
    !canManageRequests(user) &&
    (await getBookQuota(requestUser)).restricted
  ) {
    throw new BookRequestError(
      'You have reached your limit for audiobook requests.',
      403
    );
  }

  const catalogBook = mapCatalogBook(await readCatalog(body.asin));
  const [current] = await addAvailability([catalogBook]);

  if (
    current.status === MediaStatus.AVAILABLE &&
    !(current.similarCopyOnly && body.anotherRecording)
  ) {
    throw new BookRequestError('This book is already in your library.', 409);
  }

  let book = await bookRepository.findOne({
    where: { asin: catalogBook.asin },
  });

  if (
    book &&
    (await requestRepository.count({
      where: { book: { id: book.id }, status: In(ACTIVE) },
    })) > 0
  ) {
    throw new BookRequestError('This book has already been requested.', 409);
  }

  book = book ?? new Book();
  Object.assign(book, {
    asin: catalogBook.asin,
    title: catalogBook.title,
    subtitle: catalogBook.subtitle ?? null,
    authors: catalogBook.authors,
    narrators: catalogBook.narrators,
    series: catalogBook.series,
    description: catalogBook.description ?? null,
    imageUrl: catalogBook.imageUrl ?? null,
    releaseDate: catalogBook.releaseDate ?? null,
    runtimeMinutes: catalogBook.runtimeMinutes ?? null,
    language: catalogBook.language ?? null,
    status: MediaStatus.PENDING,
  });
  await bookRepository.save(book);

  const approved =
    getSettings().books.autoApprove ||
    user.hasPermission([Permission.AUTO_APPROVE, Permission.MANAGE_REQUESTS], {
      type: 'or',
    });
  const request = await requestRepository.save(
    new BookRequest({
      book,
      requestedBy: requestUser,
      modifiedBy: approved ? user : null,
      status: approved
        ? MediaRequestStatus.APPROVED
        : MediaRequestStatus.PENDING,
      anotherRecording: !!current.similarCopyOnly,
    })
  );

  sendNotification(
    approved ? Notification.MEDIA_AUTO_APPROVED : Notification.MEDIA_PENDING,
    request,
    book
  );

  if (approved) {
    inBackground(request.id);
  }

  return request;
};

export const requestBook = async (
  body: BookRequestBody,
  user: User
): Promise<BookRequest> => {
  let requestUser = user;

  if (body.userId && body.userId !== user.id) {
    if (
      !user.hasPermission([Permission.MANAGE_USERS, Permission.MANAGE_REQUESTS])
    ) {
      throw new BookRequestError(
        'You do not have permission to request books for somebody else.',
        403
      );
    }
    const found = await getRepository(User).findOne({
      where: { id: body.userId },
    });
    if (!found) {
      throw new BookRequestError('User not found.', 404);
    }
    requestUser = found;
  }

  if (!canRequestBooks(requestUser)) {
    throw new BookRequestError(
      'You do not have permission to request audiobooks.',
      403
    );
  }

  return userLock.dispatch(requestUser.id, () =>
    bookLock.dispatch(body.asin.toUpperCase(), () =>
      createRequest(body, user, requestUser)
    )
  );
};

const withRequest = async <T>(
  requestId: number,
  callback: (request: BookRequest) => Promise<T>
): Promise<T> => {
  const find = () =>
    getRepository(BookRequest).findOne({ where: { id: requestId } });
  const found = await find();

  if (!found) {
    throw new BookRequestError('Request not found.', 404);
  }

  return bookLock.dispatch(found.book.asin, async () => {
    const request = await find();

    if (!request) {
      throw new BookRequestError('Request not found.', 404);
    }

    return callback(request);
  });
};

/** Approves a waiting request, or sends one to Listenarr again. */
export const approveRequest = (
  requestId: number,
  user: User
): Promise<BookRequest> =>
  withRequest(requestId, async (request) => {
    if (request.status === MediaRequestStatus.COMPLETED) {
      throw new BookRequestError('This request is already complete.', 409);
    }

    const otherActive = await getRepository(BookRequest).count({
      where: {
        id: Not(request.id),
        book: { id: request.book.id },
        status: In(ACTIVE),
      },
    });

    if (otherActive > 0) {
      throw new BookRequestError(
        'There is a newer request for this book.',
        409
      );
    }

    const isNews =
      request.status === MediaRequestStatus.PENDING ||
      request.status === MediaRequestStatus.DECLINED;

    request.status = MediaRequestStatus.APPROVED;
    request.modifiedBy = user;
    request.failureReason = null;
    await getRepository(BookRequest).save(request);

    if (request.book.status !== MediaStatus.PROCESSING) {
      request.book.status = MediaStatus.PENDING;
      await getRepository(Book).save(request.book);
    }

    if (isNews) {
      sendNotification(Notification.MEDIA_APPROVED, request, request.book);
    }
    inBackground(request.id);

    return request;
  });

export const declineRequest = (
  requestId: number,
  user: User
): Promise<BookRequest> =>
  withRequest(requestId, async (request) => {
    if (request.status !== MediaRequestStatus.PENDING) {
      throw new BookRequestError(
        'Only a request that is waiting for approval can be declined.',
        409
      );
    }

    request.status = MediaRequestStatus.DECLINED;
    request.modifiedBy = user;
    await getRepository(BookRequest).save(request);
    await resetUnwantedBook(request.book);
    sendNotification(Notification.MEDIA_DECLINED, request, request.book);

    return request;
  });

export const deleteRequest = (requestId: number, user: User): Promise<void> =>
  withRequest(requestId, async (request) => {
    const isOwnPending =
      request.requestedBy.id === user.id &&
      request.status === MediaRequestStatus.PENDING;

    if (!canManageRequests(user) && !isOwnPending) {
      throw new BookRequestError(
        'You do not have permission to delete this request.',
        403
      );
    }

    await getRepository(BookRequest).delete(request.id);
    await resetUnwantedBook(request.book);
  });
