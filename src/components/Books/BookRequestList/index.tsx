import BookRequestItem from '@app/components/Books/BookRequestItem';
import Button from '@app/components/Common/Button';
import Header from '@app/components/Common/Header';
import LoadingSpinner from '@app/components/Common/LoadingSpinner';
import PageTitle from '@app/components/Common/PageTitle';
import RequestTabs from '@app/components/RequestList/RequestTabs';
import globalMessages from '@app/i18n/globalMessages';
import { announce } from '@app/utils/announce';
import defineMessages from '@app/utils/defineMessages';
import { ChevronLeftIcon, ChevronRightIcon } from '@heroicons/react/24/solid';
import type { BookRequestsResponse } from '@server/interfaces/api/bookInterfaces';
import { useRouter } from 'next/router';
import { useEffect } from 'react';
import { useIntl } from 'react-intl';
import useSWR from 'swr';

const messages = defineMessages('components.Books.BookRequestList', {
  bookrequests: 'Book Requests',
  show: 'Show',
  waiting: 'Waiting for approval',
  page: 'Page {page} of {pages}',
  count: '{count, plural, =0 {No requests} one {# request} other {# requests}}',
  pagination: 'Pages',
});

const PAGE_SIZE = 10;
const FILTERS = [
  'all',
  'pending',
  'processing',
  'available',
  'failed',
  'declined',
] as const;

const BookRequestList = () => {
  const intl = useIntl();
  const router = useRouter();
  const filter =
    FILTERS.find((value) => value === router.query.filter) ?? 'all';
  const page = Math.max(Number(router.query.page) || 1, 1);
  const { data, mutate } = useSWR<BookRequestsResponse>(
    `/api/v1/book/request?take=${PAGE_SIZE}&skip=${
      (page - 1) * PAGE_SIZE
    }&filter=${filter}`,
    {
      refreshInterval: (latest) =>
        latest?.results.some((request) => request.book.download) ? 30000 : 0,
      keepPreviousData: true,
    }
  );
  const pages = data?.pageInfo.pages ?? 0;

  const summary = data
    ? [
        intl.formatMessage(messages.count, { count: data.pageInfo.results }),
        pages > 1 ? intl.formatMessage(messages.page, { page, pages }) : '',
      ]
        .filter((part) => !!part)
        .join(', ')
    : '';

  useEffect(() => {
    announce(summary);
  }, [summary]);

  const open = (next: { filter?: string; page?: number }) =>
    router.push(
      {
        pathname: '/requests/books',
        query: {
          filter: next.filter ?? filter,
          ...(next.page && next.page > 1 ? { page: next.page } : {}),
        },
      },
      undefined,
      { shallow: true }
    );

  return (
    <>
      <PageTitle title={intl.formatMessage(messages.bookrequests)} />
      <div className="mb-4 flex flex-col justify-between gap-2 sm:flex-row sm:items-end">
        <Header>{intl.formatMessage(messages.bookrequests)}</Header>
        <div className="sm:w-64">
          <label htmlFor="book-filter">
            {intl.formatMessage(messages.show)}
          </label>
          <select
            id="book-filter"
            value={filter}
            onChange={(e) => open({ filter: e.target.value })}
          >
            <option value="all">
              {intl.formatMessage(globalMessages.all)}
            </option>
            <option value="pending">
              {intl.formatMessage(messages.waiting)}
            </option>
            <option value="processing">
              {intl.formatMessage(globalMessages.processing)}
            </option>
            <option value="available">
              {intl.formatMessage(globalMessages.available)}
            </option>
            <option value="failed">
              {intl.formatMessage(globalMessages.failed)}
            </option>
            <option value="declined">
              {intl.formatMessage(globalMessages.declined)}
            </option>
          </select>
        </div>
      </div>
      <RequestTabs />
      {!data ? (
        <LoadingSpinner />
      ) : (
        <>
          <p className="mb-4 text-sm text-gray-400">{summary}</p>
          {/* eslint-disable-next-line jsx-a11y/no-redundant-roles */}
          <ul role="list" className="space-y-4">
            {data.results.map((request) => (
              <li key={request.id}>
                <BookRequestItem request={request} onChanged={() => mutate()} />
              </li>
            ))}
          </ul>
          {pages > 1 && (
            <nav
              aria-label={intl.formatMessage(messages.pagination)}
              className="actions flex justify-end gap-2"
            >
              <Button
                disabled={page <= 1}
                onClick={() => open({ page: page - 1 })}
              >
                <ChevronLeftIcon />
                <span>{intl.formatMessage(globalMessages.previous)}</span>
              </Button>
              <Button
                disabled={page >= pages}
                onClick={() => open({ page: page + 1 })}
              >
                <span>{intl.formatMessage(globalMessages.next)}</span>
                <ChevronRightIcon />
              </Button>
            </nav>
          )}
        </>
      )}
    </>
  );
};

export default BookRequestList;
