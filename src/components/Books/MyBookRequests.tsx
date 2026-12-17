import BookList from '@app/components/Books/BookList';
import defineMessages from '@app/utils/defineMessages';
import type { BookRequestsResponse } from '@server/interfaces/api/bookInterfaces';
import { uniqBy } from 'lodash';
import Link from 'next/link';
import { useIntl } from 'react-intl';
import useSWR from 'swr';

const messages = defineMessages('components.Books.MyBookRequests', {
  myrequests: 'Books You Requested',
  norequests:
    'Books you request show up here, so you can see when they arrive.',
  seeall: 'See all book requests',
});

const SHOWN = 12;

const MyBookRequests = () => {
  const intl = useIntl();
  const { data } = useSWR<BookRequestsResponse>(
    `/api/v1/book/request?take=${SHOWN}&mine=true`
  );

  if (!data) {
    return null;
  }

  const books = uniqBy(
    data.results.map((request) => request.book),
    'asin'
  );

  return (
    <section aria-labelledby="my-book-requests">
      <h2 id="my-book-requests" className="slider-title mb-4">
        {intl.formatMessage(messages.myrequests)}
      </h2>
      {books.length === 0 ? (
        <p className="text-gray-400">
          {intl.formatMessage(messages.norequests)}
        </p>
      ) : (
        <BookList books={books} />
      )}
      {data.pageInfo.results > SHOWN && (
        <p className="mt-4">
          <Link
            href="/requests/books"
            className="text-indigo-400 hover:underline"
          >
            {intl.formatMessage(messages.seeall)}
          </Link>
        </p>
      )}
    </section>
  );
};

export default MyBookRequests;
