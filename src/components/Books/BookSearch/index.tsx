import BookList from '@app/components/Books/BookList';
import bookMessages from '@app/components/Books/messages';
import MyBookRequests from '@app/components/Books/MyBookRequests';
import Alert from '@app/components/Common/Alert';
import Button from '@app/components/Common/Button';
import Header from '@app/components/Common/Header';
import LoadingSpinner from '@app/components/Common/LoadingSpinner';
import PageTitle from '@app/components/Common/PageTitle';
import { encodeURIExtraParams } from '@app/hooks/useDiscover';
import { announce } from '@app/utils/announce';
import defineMessages from '@app/utils/defineMessages';
import { MagnifyingGlassIcon } from '@heroicons/react/24/solid';
import type {
  BookQuotaResponse,
  BookSearchResponse,
} from '@server/interfaces/api/bookInterfaces';
import { useRouter } from 'next/router';
import { useEffect, useState } from 'react';
import { useIntl } from 'react-intl';
import useSWR from 'swr';

const messages = defineMessages('components.Books.BookSearch', {
  searchlabel: 'Title, author or series',
  search: 'Search',
  searchbooks: 'Search Books',
  searching: 'Searching for {query}',
  results:
    '{count, plural, =0 {No books} one {# book} other {# books}} found for {query}',
  noresultstip: 'Check the spelling, or try just the author or the title.',
  quota:
    '{remaining, plural, =0 {You cannot request any more books right now.} one {You can request # more book.} other {You can request # more books.}} The limit is {limit} {days, plural, =0 {in total} one {per day} other {every # days}}.',
});

const BookSearch = () => {
  const intl = useIntl();
  const router = useRouter();
  const query = String(router.query.q ?? '').trim();
  const [value, setValue] = useState(query);
  const { data, error, isLoading, mutate } = useSWR<BookSearchResponse>(
    query ? `/api/v1/book/search?query=${encodeURIExtraParams(query)}` : null,
    { revalidateOnFocus: false, shouldRetryOnError: false }
  );
  const { data: quota, mutate: revalidateQuota } =
    useSWR<BookQuotaResponse>('/api/v1/book/quota');

  // Going back and forth changes the query without the form
  useEffect(() => {
    setValue(query);
  }, [query]);

  const count = data?.results.length;
  const summary =
    count !== undefined && query
      ? intl.formatMessage(messages.results, { count, query })
      : undefined;

  useEffect(() => {
    if (isLoading && query) {
      announce(intl.formatMessage(messages.searching, { query }));
    }
  }, [isLoading, query, intl]);

  useEffect(() => {
    if (summary) {
      announce(summary);
    }
  }, [summary]);

  useEffect(() => {
    if (error) {
      announce(intl.formatMessage(bookMessages.listenarrdown), true);
    }
  }, [error, intl]);

  return (
    <>
      <PageTitle title={[query, intl.formatMessage(bookMessages.books)]} />
      <div className="mb-5 mt-1">
        <Header>{intl.formatMessage(bookMessages.books)}</Header>
      </div>
      <form
        role="search"
        aria-label={intl.formatMessage(messages.searchbooks)}
        className="mb-6 max-w-2xl"
        onSubmit={(e) => {
          e.preventDefault();
          const next = value.trim();
          if (next && next !== query) {
            router.push({ pathname: '/books', query: { q: next } });
          } else if (next) {
            mutate();
            if (summary) {
              announce(summary);
            }
          }
        }}
      >
        <label htmlFor="book_search">
          {intl.formatMessage(messages.searchlabel)}
        </label>
        <div className="flex gap-2">
          <input
            id="book_search"
            type="text"
            inputMode="search"
            enterKeyHint="search"
            autoComplete="off"
            autoCorrect="off"
            spellCheck={false}
            value={value}
            onChange={(e) => setValue(e.target.value)}
          />
          <Button type="submit" buttonType="primary">
            <MagnifyingGlassIcon />
            <span>{intl.formatMessage(messages.search)}</span>
          </Button>
        </div>
        {quota && !!quota.limit && (
          <p className="mt-2 text-sm text-gray-400">
            {intl.formatMessage(messages.quota, {
              remaining: quota.remaining ?? 0,
              limit: quota.limit,
              days: quota.days ?? 0,
            })}
          </p>
        )}
      </form>
      {!query ? (
        <MyBookRequests />
      ) : isLoading ? (
        <LoadingSpinner />
      ) : error || !data ? (
        <Alert
          type="error"
          title={
            error?.response?.data?.message ??
            intl.formatMessage(bookMessages.listenarrdown)
          }
        />
      ) : (
        <section aria-labelledby="book-results">
          <h2 id="book-results" className="slider-title mb-4">
            {summary}
          </h2>
          {data.audiobookshelfUnavailable && (
            <Alert
              title={intl.formatMessage(bookMessages.audiobookshelfdown)}
            />
          )}
          {data.results.length === 0 ? (
            <p className="text-gray-400">
              {intl.formatMessage(messages.noresultstip)}
            </p>
          ) : (
            <BookList
              books={data.results}
              onRequested={() => {
                mutate();
                revalidateQuota();
              }}
            />
          )}
        </section>
      )}
    </>
  );
};

export default BookSearch;
