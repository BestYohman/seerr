import BookList from '@app/components/Books/BookList';
import { encodeURIExtraParams } from '@app/hooks/useDiscover';
import useSettings from '@app/hooks/useSettings';
import { announce } from '@app/utils/announce';
import defineMessages from '@app/utils/defineMessages';
import { ArrowRightCircleIcon } from '@heroicons/react/24/outline';
import type { BookSearchResponse } from '@server/interfaces/api/bookInterfaces';
import Link from 'next/link';
import { useEffect } from 'react';
import { useIntl } from 'react-intl';
import useSWR from 'swr';

const messages = defineMessages('components.Books.BookMatches', {
  books: 'Books',
  moviesandseries: 'Movies & Series',
  found: '{count, plural, one {# book} other {# books}} found',
  seeall: 'See all {count} books',
});

const SHOWN = 3;

/** The first few books for the search field at the top of every page. */
const BookMatches = ({ query }: { query: string }) => {
  const intl = useIntl();
  const { currentSettings } = useSettings();
  const { data, mutate } = useSWR<BookSearchResponse>(
    currentSettings.booksEnabled && query.trim()
      ? `/api/v1/book/search?query=${encodeURIExtraParams(query.trim())}`
      : null,
    { revalidateOnFocus: false, shouldRetryOnError: false }
  );
  const count = data?.results.length ?? 0;

  useEffect(() => {
    if (count > 0) {
      announce(intl.formatMessage(messages.found, { count }));
    }
  }, [count, intl]);

  if (!data || count === 0) {
    return null;
  }

  return (
    <>
      <section className="mb-8" aria-labelledby="book-matches">
        <h2 id="book-matches" className="slider-title mb-4">
          {intl.formatMessage(messages.books)}
        </h2>
        <BookList
          books={data.results.slice(0, SHOWN)}
          onRequested={() => mutate()}
        />
        {count > SHOWN && (
          <p className="mt-4">
            <Link
              href={{ pathname: '/books', query: { q: query.trim() } }}
              className="inline-flex items-center font-medium text-indigo-400 hover:underline"
            >
              {intl.formatMessage(messages.seeall, { count })}
              <ArrowRightCircleIcon className="ml-2 h-5 w-5" />
            </Link>
          </p>
        )}
      </section>
      <h2 className="slider-title mb-4">
        {intl.formatMessage(messages.moviesandseries)}
      </h2>
    </>
  );
};

export default BookMatches;
