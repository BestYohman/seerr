import ListenarrAPI from '@server/api/listenarr';
import { MediaRequestStatus, MediaStatus } from '@server/constants/media';
import { getRepository } from '@server/datasource';
import { Book } from '@server/entity/Book';
import { BookRequest } from '@server/entity/BookRequest';
import type { User } from '@server/entity/User';
import type {
  BookDetailsResponse,
  BookQuotaResponse,
  BookRequestBody,
  BookRequestResult,
  BookRequestsResponse,
  BookResult,
  BookSearchResponse,
} from '@server/interfaces/api/bookInterfaces';
import {
  addAvailability,
  mapCatalogBook,
  mapStoredBook,
} from '@server/lib/books/catalog';
import bookLibrary from '@server/lib/books/library';
import {
  BookRequestError,
  approveRequest,
  canManageRequests,
  declineRequest,
  deleteRequest,
  getBookQuota,
  requestBook,
} from '@server/lib/books/requests';
import { Permission } from '@server/lib/permissions';
import { getSettings } from '@server/lib/settings';
import logger from '@server/logger';
import { isAuthenticated } from '@server/middleware/auth';
import type { NextFunction } from 'express';
import { Router } from 'express';
import { In } from 'typeorm';

const bookRoutes = Router();

const UNAVAILABLE = {
  status: 503,
  message: 'Listenarr is not answering. Try again in a few minutes.',
};

const fail = (e: unknown, next: NextFunction, context: string): void => {
  if (e instanceof BookRequestError) {
    return next({ status: e.status, message: e.message });
  }
  logger.error(context, {
    label: 'Books',
    errorMessage: e instanceof Error ? e.message : String(e),
  });
  next({ status: 500, message: 'Something went wrong.' });
};

const canSeeAllRequests = (user?: User): boolean =>
  !!user?.hasPermission([Permission.MANAGE_REQUESTS, Permission.REQUEST_VIEW], {
    type: 'or',
  });

const mapRequests = async (
  requests: BookRequest[],
  user?: User
): Promise<BookRequestResult[]> => {
  const books = await addAvailability(
    requests.map((request) => mapStoredBook(request.book))
  );

  return requests.map((request, index) => ({
    id: request.id,
    status: request.status,
    createdAt: request.createdAt,
    updatedAt: request.updatedAt,
    // can name folders and addresses on the server
    failureReason: canManageRequests(user) ? request.failureReason : undefined,
    book: books[index],
    requestedBy: request.requestedBy.filter(),
    modifiedBy: request.modifiedBy?.filter(),
  }));
};

bookRoutes.use((_req, _res, next) => {
  if (!getSettings().books.listenarr.enabled) {
    return next({ status: 404, message: 'Audiobook requests are turned off.' });
  }
  next();
});

bookRoutes.get<unknown, BookSearchResponse>(
  '/search',
  async (req, res, next) => {
    const query = String(req.query.query ?? '').trim();

    if (!query) {
      return next({ status: 400, message: 'Enter something to search for.' });
    }

    try {
      const found = await new ListenarrAPI(
        getSettings().books.listenarr
      ).search(query);
      const seen = new Set<string>();
      const results = found.map(mapCatalogBook).filter((book) => {
        if (!book.asin || !book.title || seen.has(book.asin)) {
          return false;
        }
        seen.add(book.asin);
        return true;
      });

      return res.status(200).json({
        results: await addAvailability(results),
        audiobookshelfUnavailable: bookLibrary.isAudiobookshelfFailing(),
      });
    } catch (e) {
      logger.error('Failed to search for books', {
        label: 'Books',
        errorMessage: e.message,
      });
      return next(UNAVAILABLE);
    }
  }
);

bookRoutes.get<{ asin: string }, { results: BookResult[] }>(
  '/series/:asin',
  async (req, res, next) => {
    try {
      const books = await new ListenarrAPI(
        getSettings().books.listenarr
      ).getSeriesBooks(req.params.asin);

      return res.status(200).json({
        results: await addAvailability(
          books
            .map(mapCatalogBook)
            .filter((book) => !!book.asin && !!book.title)
        ),
      });
    } catch (e) {
      logger.error('Failed to get the books of a series', {
        label: 'Books',
        errorMessage: e.message,
      });
      return next(UNAVAILABLE);
    }
  }
);

bookRoutes.get<unknown, BookQuotaResponse>('/quota', async (req, res, next) => {
  try {
    return res.status(200).json(await getBookQuota(req.user as User));
  } catch (e) {
    fail(e, next, 'Failed to read the limit for book requests');
  }
});

const FILTERS: Record<string, MediaRequestStatus[]> = {
  pending: [MediaRequestStatus.PENDING],
  processing: [MediaRequestStatus.APPROVED],
  available: [MediaRequestStatus.COMPLETED],
  failed: [MediaRequestStatus.FAILED],
  declined: [MediaRequestStatus.DECLINED],
};

bookRoutes.get<unknown, BookRequestsResponse>(
  '/request',
  async (req, res, next) => {
    try {
      const take = Math.min(Math.max(Number(req.query.take) || 10, 1), 100);
      const skip = Math.max(Number(req.query.skip) || 0, 0);
      const statuses = FILTERS[String(req.query.filter)];
      const onlyMine =
        !canSeeAllRequests(req.user) || String(req.query.mine) === 'true';
      const [requests, count] = await getRepository(BookRequest).findAndCount({
        where: {
          ...(statuses ? { status: In(statuses) } : {}),
          ...(onlyMine ? { requestedBy: { id: req.user?.id } } : {}),
        },
        order: { id: 'DESC' },
        take,
        skip,
      });

      return res.status(200).json({
        pageInfo: {
          pages: Math.ceil(count / take),
          pageSize: take,
          results: count,
          page: Math.floor(skip / take) + 1,
        },
        results: await mapRequests(requests, req.user),
      });
    } catch (e) {
      fail(e, next, 'Failed to list book requests');
    }
  }
);

bookRoutes.get('/request/count', async (req, res, next) => {
  try {
    const pending = await getRepository(BookRequest).count({
      where: {
        status: MediaRequestStatus.PENDING,
        ...(canSeeAllRequests(req.user)
          ? {}
          : { requestedBy: { id: req.user?.id } }),
      },
    });

    return res.status(200).json({ pending });
  } catch (e) {
    fail(e, next, 'Failed to count book requests');
  }
});

bookRoutes.post<unknown, BookRequestResult, BookRequestBody>(
  '/request',
  async (req, res, next) => {
    try {
      const request = await requestBook(req.body, req.user as User);
      const [result] = await mapRequests([request], req.user);

      return res.status(201).json(result);
    } catch (e) {
      fail(e, next, 'Failed to request a book');
    }
  }
);

bookRoutes.post<{ requestId: string }, BookRequestResult>(
  '/request/:requestId/approve',
  isAuthenticated(Permission.MANAGE_REQUESTS),
  async (req, res, next) => {
    try {
      const request = await approveRequest(
        Number(req.params.requestId),
        req.user as User
      );
      const [result] = await mapRequests([request], req.user);

      return res.status(200).json(result);
    } catch (e) {
      fail(e, next, 'Failed to approve a book request');
    }
  }
);

bookRoutes.post<{ requestId: string }, BookRequestResult>(
  '/request/:requestId/decline',
  isAuthenticated(Permission.MANAGE_REQUESTS),
  async (req, res, next) => {
    try {
      const request = await declineRequest(
        Number(req.params.requestId),
        req.user as User
      );
      const [result] = await mapRequests([request], req.user);

      return res.status(200).json(result);
    } catch (e) {
      fail(e, next, 'Failed to decline a book request');
    }
  }
);

bookRoutes.delete<{ requestId: string }>(
  '/request/:requestId',
  async (req, res, next) => {
    try {
      await deleteRequest(Number(req.params.requestId), req.user as User);

      return res.status(204).send();
    } catch (e) {
      fail(e, next, 'Failed to delete a book request');
    }
  }
);

bookRoutes.get<{ asin: string }, BookDetailsResponse>(
  '/:asin',
  async (req, res, next) => {
    const settings = getSettings().books;
    const asin = req.params.asin.toUpperCase();

    try {
      const stored = await getRepository(Book).findOne({ where: { asin } });
      let book: BookResult | undefined;

      try {
        const found = await new ListenarrAPI(settings.listenarr).getCatalogBook(
          asin
        );
        book = found?.asin && found.title ? mapCatalogBook(found) : undefined;
      } catch (e) {
        logger.error('Failed to look up a book', {
          label: 'Books',
          asin,
          errorMessage: e.message,
        });
        // a requested book can still be shown without Listenarr
        if (!stored) {
          return next(UNAVAILABLE);
        }
      }

      if (!book && !stored) {
        return next({ status: 404, message: 'This book was not found.' });
      }

      const [result] = await addAvailability([
        book ?? mapStoredBook(stored as Book),
      ]);
      const requests = stored
        ? await getRepository(BookRequest).find({
            where: {
              book: { id: stored.id },
              ...(canSeeAllRequests(req.user)
                ? {}
                : { requestedBy: { id: req.user?.id } }),
            },
            order: { id: 'DESC' },
          })
        : [];
      const audiobookshelf = await bookLibrary.getAudiobookshelf();
      const itemId =
        audiobookshelf?.findByAsin(asin) ??
        audiobookshelf?.findByTitle({
          ...result,
          series: result.series.map((series) => series.name),
        });
      const listenarrId = (await bookLibrary.getListenarrBooks())?.get(
        asin
      )?.id;

      return res.status(200).json({
        ...result,
        requests: await mapRequests(requests, req.user),
        audiobookshelfUrl:
          itemId && result.status === MediaStatus.AVAILABLE
            ? `${
                settings.audiobookshelf.externalUrl ||
                settings.audiobookshelf.url
              }/item/${itemId}`
            : undefined,
        listenarrUrl:
          listenarrId && canManageRequests(req.user)
            ? `${
                settings.listenarr.externalUrl || settings.listenarr.url
              }/audiobooks/${listenarrId}`
            : undefined,
        audiobookshelfUnavailable: bookLibrary.isAudiobookshelfFailing(),
      });
    } catch (e) {
      fail(e, next, 'Failed to show a book');
    }
  }
);

export default bookRoutes;
