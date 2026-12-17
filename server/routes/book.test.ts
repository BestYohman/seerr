import assert from 'node:assert/strict';
import {
  after,
  afterEach,
  before,
  beforeEach,
  describe,
  it,
  mock,
} from 'node:test';

import type { AudiobookshelfItem } from '@server/api/audiobookshelf';
import type { ListenarrCatalogBook } from '@server/api/listenarr';
import { MediaRequestStatus, MediaStatus } from '@server/constants/media';
import { getRepository } from '@server/datasource';
import { Book } from '@server/entity/Book';
import { BookRequest } from '@server/entity/BookRequest';
import { User } from '@server/entity/User';
import bookLibrary from '@server/lib/books/library';
import { allSent } from '@server/lib/books/requests';
import bookSync from '@server/lib/books/sync';
import notificationManager, { Notification } from '@server/lib/notifications';
import { Permission } from '@server/lib/permissions';
import { getSettings } from '@server/lib/settings';
import { checkUser } from '@server/middleware/auth';
import { setupTestDb } from '@server/test/db';
import {
  FakeAudiobookshelf,
  FakeListenarr,
} from '@server/test/fakeBookServers';
import type { Express } from 'express';
import express from 'express';
import session from 'express-session';
import request from 'supertest';
import authRoutes from './auth';
import bookRoutes from './book';

const notifications = mock.method(
  notificationManager,
  'sendNotification',
  () => undefined
).mock;

const listenarr = new FakeListenarr();
const audiobookshelf = new FakeAudiobookshelf();
let app: Express;

const HAIL_MARY: ListenarrCatalogBook = {
  asin: 'B08G9PRS1K',
  title: 'Project Hail Mary',
  authors: [{ name: 'Andy Weir', asin: 'B00G0WYW92' }],
  narrators: [{ name: 'Ray Porter' }],
  description: '<p>Ryland Grace &amp; a friend.</p><p>Alone.</p>',
  imageUrl: 'https://m.media-amazon.com/images/I/hail.jpg',
  lengthMinutes: 970,
  language: 'english',
  releaseDate: '2021-05-04T00:00:00Z',
  bookFormat: 'unabridged',
};
const MARTIAN: ListenarrCatalogBook = {
  asin: 'B082BHJMFF',
  title: 'The Martian',
  authors: [{ name: 'Andy Weir' }],
  narrators: [{ name: 'Wil Wheaton' }],
  series: [{ asin: 'B0SERIES01', name: 'The Martian', position: '1' }],
  lengthMinutes: 656,
  releaseDate: '2020-01-01',
  bookFormat: 'unabridged',
};

const shelfItem = (
  title: string,
  authorName: string,
  asin?: string
): AudiobookshelfItem => ({
  id: `item-${title}`,
  media: { numAudioFiles: 1, metadata: { title, authorName, asin } },
});

before(async () => {
  await listenarr.start();
  await audiobookshelf.start();
  app = express();
  app.use(express.json());
  app.use(session({ secret: 'test', resave: false, saveUninitialized: false }));
  app.use(checkUser);
  app.use('/auth', authRoutes);
  app.use('/book', bookRoutes);
  app.use(
    (
      err: { status?: number; message?: string },
      _req: express.Request,
      res: express.Response,
      // eslint-disable-next-line @typescript-eslint/no-unused-vars
      _next: express.NextFunction
    ) => {
      res.status(err.status ?? 500).json({ message: err.message });
    }
  );
});

after(() => {
  listenarr.stop();
  audiobookshelf.stop();
});

// the next test starts with another database
afterEach(allSent);

setupTestDb();

beforeEach(() => {
  notifications.resetCalls();
  listenarr.catalog = [HAIL_MARY, MARTIAN];
  listenarr.library = [];
  listenarr.queue = [];
  listenarr.added = [];
  listenarr.searchedFor = [];
  listenarr.addError = undefined;
  listenarr.broken = false;
  audiobookshelf.items = [];
  audiobookshelf.broken = false;
  getSettings().books = {
    listenarr: {
      enabled: true,
      url: listenarr.url,
      apiKey: 'listenarr-key',
      externalUrl: '',
      region: 'us',
      qualityProfileId: 2,
      rootFolder: 'F:\\Books',
      searchNow: true,
    },
    audiobookshelf: {
      enabled: true,
      url: audiobookshelf.url,
      apiKey: 'audiobookshelf-key',
      externalUrl: 'https://books.example.com',
    },
    autoApprove: false,
    quota: { quotaLimit: 0, quotaDays: 7 },
  };
  bookLibrary.reset();
});

const login = async (name: 'admin' | 'demo') => {
  getSettings().main.localLogin = true;
  const agent = request.agent(app);
  const res = await agent
    .post('/auth/local')
    .send({ email: `${name}@seerr.dev`, password: 'test1234' });
  assert.equal(res.status, 200);
  return agent;
};

const setPermissions = async (permissions: number) => {
  await getRepository(User).update(
    { email: 'demo@seerr.dev' },
    { permissions }
  );
};

const sent = () =>
  notifications.calls.map(
    (call) => Notification[call.arguments[0] as unknown as number]
  );

/** Sending to Listenarr happens after the answer. */
const until = async (condition: () => Promise<boolean> | boolean) => {
  for (let i = 0; i < 200; i++) {
    if (await condition()) {
      return;
    }
    await new Promise((resolve) => setTimeout(resolve, 10));
  }
  assert.fail('It did not happen in time');
};

const requestStatus = async (id: number) =>
  (await getRepository(BookRequest).findOneByOrFail({ id })).status;

const bookStatus = async (asin: string) =>
  (await getRepository(Book).findOneByOrFail({ asin })).status;

describe('GET /book/search', () => {
  it('finds books and describes them', async () => {
    const agent = await login('demo');
    const res = await agent.get('/book/search?query=hail%20mary');

    assert.equal(res.status, 200);
    assert.equal(res.body.results.length, 1);
    const [book] = res.body.results;
    assert.equal(book.title, 'Project Hail Mary');
    assert.deepEqual(book.authors, ['Andy Weir']);
    assert.deepEqual(book.narrators, ['Ray Porter']);
    assert.equal(book.runtimeMinutes, 970);
    assert.equal(book.releaseDate, '2021-05-04');
    assert.equal(book.abridged, undefined);
    assert.equal(book.status, MediaStatus.UNKNOWN);
  });

  it('marks books that Audiobookshelf has', async () => {
    audiobookshelf.items = [
      shelfItem('Something else entirely', 'Nobody', HAIL_MARY.asin as string),
      shelfItem('The Martian: A Novel', 'Andy Weir'),
    ];
    const agent = await login('demo');
    const res = await agent.get('/book/search?query=weir');
    const [exact, similar] = res.body.results;

    assert.equal(exact.status, MediaStatus.AVAILABLE);
    assert.equal(exact.foundIn, 'audiobookshelf');
    assert.equal(exact.similarCopyOnly, undefined);
    assert.equal(similar.status, MediaStatus.AVAILABLE);
    assert.equal(similar.similarCopyOnly, true);
  });

  it('still works, and says so, when Audiobookshelf is down', async () => {
    audiobookshelf.broken = true;
    const agent = await login('demo');
    const res = await agent.get('/book/search?query=weir');

    assert.equal(res.status, 200);
    assert.equal(res.body.results.length, 2);
    assert.equal(res.body.audiobookshelfUnavailable, true);
  });

  it('shows a download in progress', async () => {
    listenarr.library = [
      { id: 5, asin: HAIL_MARY.asin, monitored: true, fileCount: 0 },
    ];
    listenarr.queue = [
      {
        id: 'x',
        title: 'x',
        status: 'Downloading',
        progress: 41.6,
        audiobookId: 5,
      },
    ];
    const agent = await login('demo');
    const res = await agent.get('/book/search?query=hail');

    assert.equal(res.body.results[0].status, MediaStatus.PROCESSING);
    assert.deepEqual(res.body.results[0].download, {
      status: 'downloading',
      progress: 42,
    });
  });

  it('says when Listenarr is down', async () => {
    listenarr.broken = true;
    const agent = await login('demo');
    const res = await agent.get('/book/search?query=weir');

    assert.equal(res.status, 503);
    assert.match(res.body.message, /Listenarr/);
  });

  it('needs somebody signed in', async () => {
    const bare = express();
    bare.use(session({ secret: 'x', resave: false, saveUninitialized: false }));
    bare.use(checkUser);
    const { isAuthenticated } = await import('@server/middleware/auth');
    bare.use('/book', isAuthenticated(), bookRoutes);
    const res = await request(bare).get('/book/search?query=weir');

    assert.equal(res.status, 403);
  });

  it('is off without Listenarr', async () => {
    getSettings().books.listenarr.enabled = false;
    const agent = await login('demo');

    assert.equal((await agent.get('/book/search?query=x')).status, 404);
  });
});

describe('POST /book/request', () => {
  it('waits for approval, then goes to Listenarr', async () => {
    const demo = await login('demo');
    const created = await demo
      .post('/book/request')
      .send({ asin: HAIL_MARY.asin });

    assert.equal(created.status, 201);
    assert.equal(created.body.status, MediaRequestStatus.PENDING);
    assert.equal(created.body.book.status, MediaStatus.PENDING);
    assert.deepEqual(sent(), ['MEDIA_PENDING']);
    assert.equal(listenarr.added.length, 0);

    const admin = await login('admin');
    const approved = await admin.post(
      `/book/request/${created.body.id}/approve`
    );

    assert.equal(approved.status, 200);
    await until(
      async () =>
        (await bookStatus(HAIL_MARY.asin as string)) === MediaStatus.PROCESSING
    );

    const [added] = listenarr.added;
    assert.equal(added.autoSearch, true);
    assert.equal(added.monitored, true);
    assert.equal(added.qualityProfileId, 2);
    assert.equal(added.destinationRoot, 'F:\\Books');
    assert.equal(added.metadata.asin, HAIL_MARY.asin);
    assert.deepEqual(added.metadata.authors, ['Andy Weir']);
    assert.equal(added.metadata.runtime, 970);
    assert.equal(added.metadata.publishYear, '2021');
    assert.equal(added.metadata.abridged, false);
    assert.deepEqual(sent(), ['MEDIA_PENDING', 'MEDIA_APPROVED']);
  });

  it('describes the book to the notification agents', async () => {
    const demo = await login('demo');
    await demo.post('/book/request').send({ asin: HAIL_MARY.asin });
    const payload = notifications.calls[0].arguments[1] as unknown as {
      [key: string]: unknown;
    };

    assert.equal(payload.subject, 'Project Hail Mary (2021)');
    assert.equal(payload.message, 'Ryland Grace & a friend.\n\nAlone.');
    assert.equal((payload.media as { mediaType: string }).mediaType, 'book');
  });

  it('skips approval for users who may, and when it is turned off', async () => {
    const admin = await login('admin');
    const first = await admin
      .post('/book/request')
      .send({ asin: HAIL_MARY.asin });
    assert.equal(first.body.status, MediaRequestStatus.APPROVED);

    getSettings().books.autoApprove = true;
    const demo = await login('demo');
    const second = await demo
      .post('/book/request')
      .send({ asin: MARTIAN.asin });
    assert.equal(second.body.status, MediaRequestStatus.APPROVED);

    await until(() => listenarr.added.length === 2);
    assert.deepEqual(sent(), ['MEDIA_AUTO_APPROVED', 'MEDIA_AUTO_APPROVED']);
  });

  it('refuses a book that is already there', async () => {
    audiobookshelf.items = [
      shelfItem('x', 'y', (HAIL_MARY.asin as string).toLowerCase()),
    ];
    const demo = await login('demo');
    const res = await demo
      .post('/book/request')
      .send({ asin: HAIL_MARY.asin, anotherRecording: true });

    assert.equal(res.status, 409);
    assert.match(res.body.message, /already in your library/);
  });

  it('takes another recording of a book only when asked to', async () => {
    audiobookshelf.items = [shelfItem('Project Hail Mary', 'Andy Weir')];
    const demo = await login('demo');
    const refused = await demo
      .post('/book/request')
      .send({ asin: HAIL_MARY.asin });
    assert.equal(refused.status, 409);

    const taken = await demo
      .post('/book/request')
      .send({ asin: HAIL_MARY.asin, anotherRecording: true });
    assert.equal(taken.status, 201);

    // the copy that was there all along does not answer the request
    await bookSync.run();
    assert.equal(
      await requestStatus(taken.body.id),
      MediaRequestStatus.PENDING
    );
  });

  it('refuses a second request, also at the same moment', async () => {
    const demo = await login('demo');
    const admin = await login('admin');
    const results = await Promise.all([
      demo.post('/book/request').send({ asin: HAIL_MARY.asin }),
      admin.post('/book/request').send({ asin: HAIL_MARY.asin }),
    ]);

    assert.deepEqual(results.map((res) => res.status).sort(), [201, 409]);
  });

  it('checks permission', async () => {
    await setPermissions(Permission.REQUEST_MOVIE);
    const demo = await login('demo');
    const refused = await demo
      .post('/book/request')
      .send({ asin: HAIL_MARY.asin });
    assert.equal(refused.status, 403);

    await setPermissions(Permission.REQUEST_BOOK);
    const allowed = await demo
      .post('/book/request')
      .send({ asin: HAIL_MARY.asin });
    assert.equal(allowed.status, 201);
  });

  it('does not let people request in the name of others', async () => {
    const demo = await login('demo');
    const refused = await demo
      .post('/book/request')
      .send({ asin: HAIL_MARY.asin, userId: 1 });
    assert.equal(refused.status, 403);

    const admin = await login('admin');
    const other = await getRepository(User).findOneByOrFail({
      email: 'demo@seerr.dev',
    });
    const allowed = await admin
      .post('/book/request')
      .send({ asin: HAIL_MARY.asin, userId: other.id });
    assert.equal(allowed.status, 201);
    assert.equal(allowed.body.requestedBy.id, other.id);
  });

  it('keeps to the limit', async () => {
    getSettings().books.quota = { quotaLimit: 1, quotaDays: 7 };
    const demo = await login('demo');
    assert.equal(
      (await demo.post('/book/request').send({ asin: HAIL_MARY.asin })).status,
      201
    );
    const refused = await demo
      .post('/book/request')
      .send({ asin: MARTIAN.asin });
    assert.equal(refused.status, 403);
    assert.match(refused.body.message, /limit/);

    const quota = await demo.get('/book/quota');
    assert.equal(quota.body.remaining, 0);
    assert.equal(quota.body.restricted, true);
  });

  it('answers 404 for a book that does not exist', async () => {
    const demo = await login('demo');
    const res = await demo.post('/book/request').send({ asin: 'B000000000' });

    assert.equal(res.status, 404);
  });
});

describe('sending to Listenarr', () => {
  it('keeps the reason when Listenarr refuses, and can try again', async () => {
    listenarr.addError = { status: 400, message: 'No root folder configured' };
    const admin = await login('admin');
    const { body } = await admin
      .post('/book/request')
      .send({ asin: HAIL_MARY.asin });

    await until(
      async () => (await requestStatus(body.id)) === MediaRequestStatus.FAILED
    );
    await until(() => sent().includes('MEDIA_FAILED'));
    const list = await admin.get('/book/request');
    assert.equal(
      list.body.results[0].failureReason,
      'No root folder configured'
    );

    listenarr.addError = undefined;
    await admin.post(`/book/request/${body.id}/approve`);
    await until(
      async () =>
        (await bookStatus(HAIL_MARY.asin as string)) === MediaStatus.PROCESSING
    );
    assert.equal(await requestStatus(body.id), MediaRequestStatus.APPROVED);
    // trying again is not news to the person who asked
    assert.ok(!sent().includes('MEDIA_APPROVED'));
  });

  it('uses the book Listenarr already has', async () => {
    listenarr.library = [
      { id: 7, asin: HAIL_MARY.asin, monitored: false, fileCount: 0 },
    ];
    const admin = await login('admin');
    await admin.post('/book/request').send({ asin: HAIL_MARY.asin });

    await until(() => listenarr.searchedFor.length === 1);
    assert.deepEqual(listenarr.searchedFor, [7]);
    assert.equal(listenarr.library[0].monitored, true);
    assert.equal(listenarr.added.length, 0);
  });
});

describe('bookSync', () => {
  const requestAndSend = async () => {
    const admin = await login('admin');
    const { body } = await admin
      .post('/book/request')
      .send({ asin: HAIL_MARY.asin });
    await until(
      async () =>
        (await bookStatus(HAIL_MARY.asin as string)) === MediaStatus.PROCESSING
    );
    notifications.resetCalls();
    return body.id as number;
  };

  it('completes a request once Listenarr has the files', async () => {
    const id = await requestAndSend();

    await bookSync.run();
    assert.equal(await requestStatus(id), MediaRequestStatus.APPROVED);

    listenarr.library[0].fileCount = 1;
    await bookSync.run();
    assert.equal(await requestStatus(id), MediaRequestStatus.COMPLETED);
    assert.equal(
      await bookStatus(HAIL_MARY.asin as string),
      MediaStatus.AVAILABLE
    );
    assert.deepEqual(sent(), ['MEDIA_AVAILABLE']);

    await bookSync.run();
    assert.deepEqual(sent(), ['MEDIA_AVAILABLE']);
  });

  it('completes a request once Audiobookshelf has the book', async () => {
    const id = await requestAndSend();
    audiobookshelf.items = [shelfItem('Project Hail Mary', 'Andy Weir')];

    await bookSync.run();
    assert.equal(await requestStatus(id), MediaRequestStatus.COMPLETED);
  });

  it('lets a deleted book be requested again', async () => {
    await requestAndSend();
    listenarr.library[0].fileCount = 1;
    await bookSync.run();

    listenarr.library = [];
    await bookSync.run();
    assert.equal(
      await bookStatus(HAIL_MARY.asin as string),
      MediaStatus.DELETED
    );

    const demo = await login('demo');
    const again = await demo
      .post('/book/request')
      .send({ asin: HAIL_MARY.asin });
    assert.equal(again.status, 201);
  });

  it('does not take a server that is down for an empty one', async () => {
    await requestAndSend();
    listenarr.library[0].fileCount = 1;
    await bookSync.run();

    listenarr.library = [];
    audiobookshelf.broken = true;
    await bookSync.run();
    assert.equal(
      await bookStatus(HAIL_MARY.asin as string),
      MediaStatus.AVAILABLE
    );

    audiobookshelf.broken = false;
    listenarr.broken = true;
    await bookSync.run();
    assert.equal(
      await bookStatus(HAIL_MARY.asin as string),
      MediaStatus.AVAILABLE
    );
  });

  it('frees books whose requests went away with a user', async () => {
    const demo = await login('demo');
    await demo.post('/book/request').send({ asin: HAIL_MARY.asin });
    await getRepository(BookRequest).deleteAll();

    await bookSync.run();
    assert.equal(
      await bookStatus(HAIL_MARY.asin as string),
      MediaStatus.UNKNOWN
    );
  });
});

describe('managing requests', () => {
  it('shows people only their own requests', async () => {
    const admin = await login('admin');
    const demo = await login('demo');
    await admin.post('/book/request').send({ asin: HAIL_MARY.asin });
    await demo.post('/book/request').send({ asin: MARTIAN.asin });

    const all = await admin.get('/book/request');
    assert.equal(all.body.pageInfo.results, 2);
    const own = await demo.get('/book/request');
    assert.equal(own.body.pageInfo.results, 1);
    assert.equal(own.body.results[0].book.title, 'The Martian');
    assert.equal(own.body.results[0].requestedBy.email, undefined);

    const book = await demo.get(`/book/${HAIL_MARY.asin}`);
    assert.equal(book.body.requests.length, 0);
  });

  it('declines, and the book can be requested again', async () => {
    const demo = await login('demo');
    const admin = await login('admin');
    const { body } = await demo
      .post('/book/request')
      .send({ asin: HAIL_MARY.asin });

    assert.equal(
      (await demo.post(`/book/request/${body.id}/decline`)).status,
      403
    );
    assert.equal(
      (await demo.post(`/book/request/${body.id}/approve`)).status,
      403
    );
    assert.equal(
      (await admin.post(`/book/request/${body.id}/decline`)).status,
      200
    );
    assert.deepEqual(sent(), ['MEDIA_PENDING', 'MEDIA_DECLINED']);
    assert.equal(
      (await demo.post('/book/request').send({ asin: HAIL_MARY.asin })).status,
      201
    );
  });

  it('lets people take back only what still waits', async () => {
    const demo = await login('demo');
    const admin = await login('admin');
    const first = await demo
      .post('/book/request')
      .send({ asin: HAIL_MARY.asin });
    assert.equal(
      (await demo.delete(`/book/request/${first.body.id}`)).status,
      204
    );

    const second = await demo
      .post('/book/request')
      .send({ asin: HAIL_MARY.asin });
    await admin.post(`/book/request/${second.body.id}/approve`);
    assert.equal(
      (await demo.delete(`/book/request/${second.body.id}`)).status,
      403
    );
    assert.equal(
      (await admin.delete(`/book/request/${second.body.id}`)).status,
      204
    );
  });
});

describe('GET /book/:asin', () => {
  it('links to the copy in Audiobookshelf', async () => {
    audiobookshelf.items = [shelfItem('Project Hail Mary', 'Andy Weir')];
    const demo = await login('demo');
    const res = await demo.get(`/book/${HAIL_MARY.asin}`);

    assert.equal(res.body.description, 'Ryland Grace & a friend.\n\nAlone.');
    assert.equal(
      res.body.audiobookshelfUrl,
      'https://books.example.com/item/item-Project Hail Mary'
    );
  });

  it('shows a requested book while Listenarr is down', async () => {
    const demo = await login('demo');
    await demo.post('/book/request').send({ asin: HAIL_MARY.asin });
    listenarr.broken = true;
    bookLibrary.reset();

    const res = await demo.get(`/book/${HAIL_MARY.asin}`);
    assert.equal(res.status, 200);
    assert.equal(res.body.title, 'Project Hail Mary');
    assert.equal(res.body.requests.length, 1);
  });

  it('lists the books of a series', async () => {
    const demo = await login('demo');
    const res = await demo.get('/book/series/B0SERIES01');

    assert.deepEqual(
      res.body.results.map((book: { title: string }) => book.title),
      ['The Martian']
    );
  });
});
