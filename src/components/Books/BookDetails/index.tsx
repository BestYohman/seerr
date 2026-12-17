import BookCover from '@app/components/Books/BookCover';
import BookList from '@app/components/Books/BookList';
import BookRequestButton from '@app/components/Books/BookRequestButton';
import BookRequestItem from '@app/components/Books/BookRequestItem';
import BookStatusBadge from '@app/components/Books/BookStatusBadge';
import bookMessages from '@app/components/Books/messages';
import useBookText from '@app/components/Books/useBookText';
import Alert from '@app/components/Common/Alert';
import Button from '@app/components/Common/Button';
import LoadingSpinner from '@app/components/Common/LoadingSpinner';
import PageTitle from '@app/components/Common/PageTitle';
import ErrorPage from '@app/pages/_error';
import defineMessages from '@app/utils/defineMessages';
import { PlayIcon } from '@heroicons/react/24/solid';
import type {
  BookDetailsResponse,
  BookResult,
} from '@server/interfaces/api/bookInterfaces';
import Link from 'next/link';
import { useRouter } from 'next/router';
import { useIntl } from 'react-intl';
import useSWR from 'swr';

const messages = defineMessages('components.Books.BookDetails', {
  openinaudiobookshelf: 'Open in Audiobookshelf',
  openinlistenarr: 'Open in Listenarr',
  about: 'About This Book',
  nodescription: 'There is no description for this book.',
  requests: 'Requests',
  moreinseries: 'More in {series}',
  author: 'Author',
  narrator: 'Narrator',
  length: 'Length',
  released: 'Released',
  series: 'Series',
  language: 'Language',
  version: 'Version',
});

const SeriesBooks = ({
  asin,
  series,
}: {
  asin: string;
  series: { asin?: string; name: string };
}) => {
  const intl = useIntl();
  const { data, mutate } = useSWR<{ results: BookResult[] }>(
    series.asin ? `/api/v1/book/series/${series.asin}` : null,
    { revalidateOnFocus: false, shouldRetryOnError: false }
  );
  const books = data?.results.filter((book) => book.asin !== asin) ?? [];

  if (books.length === 0) {
    return null;
  }

  return (
    <section className="mt-8" aria-labelledby={`series-${series.asin}`}>
      <h2 id={`series-${series.asin}`} className="slider-title mb-4">
        {intl.formatMessage(messages.moreinseries, { series: series.name })}
      </h2>
      <BookList
        books={books}
        seriesAsin={series.asin}
        onRequested={() => mutate()}
      />
    </section>
  );
};

const BookDetails = () => {
  const intl = useIntl();
  const router = useRouter();
  const text = useBookText();
  const {
    data: book,
    error,
    mutate,
  } = useSWR<BookDetailsResponse>(
    router.query.asin ? `/api/v1/book/${router.query.asin}` : null,
    { refreshInterval: (latest) => (latest?.download ? 30000 : 0) }
  );

  if (!book && !error) {
    return <LoadingSpinner />;
  }

  if (!book) {
    return <ErrorPage statusCode={error?.response?.status ?? 500} />;
  }

  const facts: [string, React.ReactNode][] = (
    [
      [intl.formatMessage(messages.author), text.list(book.authors)],
      [intl.formatMessage(messages.narrator), text.list(book.narrators)],
      [
        intl.formatMessage(messages.series),
        book.series.map(text.series).join(', '),
      ],
      [
        intl.formatMessage(messages.length),
        book.runtimeMinutes ? text.length(book.runtimeMinutes) : '',
      ],
      [
        intl.formatMessage(messages.released),
        book.releaseDate && book.releaseDate.length === 10
          ? intl.formatDate(`${book.releaseDate}T12:00:00`, {
              year: 'numeric',
              month: 'long',
              day: 'numeric',
            })
          : (book.releaseDate ?? ''),
      ],
      [
        intl.formatMessage(messages.language),
        book.language
          ? book.language.charAt(0).toUpperCase() + book.language.slice(1)
          : '',
      ],
      [
        intl.formatMessage(messages.version),
        book.abridged ? intl.formatMessage(bookMessages.abridged) : '',
      ],
    ] as [string, React.ReactNode][]
  ).filter(([, value]) => !!value);

  return (
    <>
      <PageTitle title={book.title} />
      <div className="mt-6 flex flex-col gap-6 text-white sm:flex-row">
        <BookCover
          src={book.imageUrl}
          className="w-40 self-center shadow-lg sm:w-56 sm:self-start"
        />
        <div className="min-w-0 flex-1">
          <h1 className="text-2xl font-bold xl:text-4xl">{book.title}</h1>
          {book.subtitle && (
            <p className="mt-1 text-lg text-gray-300">{book.subtitle}</p>
          )}
          <p className="mt-1 text-gray-300">
            {intl.formatMessage(bookMessages.by, {
              names: text.list(book.authors),
            })}
          </p>
          <div className="mt-4 flex flex-wrap items-center gap-2">
            <BookStatusBadge book={book} />
            <BookRequestButton book={book} onRequested={() => mutate()} />
            {book.audiobookshelfUrl && (
              <Button
                as="a"
                buttonType="primary"
                href={book.audiobookshelfUrl}
                target="_blank"
                rel="noreferrer"
              >
                <PlayIcon />
                <span>{intl.formatMessage(messages.openinaudiobookshelf)}</span>
              </Button>
            )}
            {book.listenarrUrl && (
              <Button
                as="a"
                href={book.listenarrUrl}
                target="_blank"
                rel="noreferrer"
              >
                <span>{intl.formatMessage(messages.openinlistenarr)}</span>
              </Button>
            )}
          </div>
          {book.audiobookshelfUnavailable && (
            <div className="mt-4">
              <Alert
                title={intl.formatMessage(bookMessages.audiobookshelfdown)}
              />
            </div>
          )}
          <dl className="mt-6 grid gap-x-6 gap-y-2 text-sm sm:grid-cols-[max-content_1fr]">
            {facts.map(([name, value]) => (
              <div key={name} className="contents">
                <dt className="font-bold text-gray-300">{name}</dt>
                <dd className="mb-2 text-gray-400 sm:mb-0">{value}</dd>
              </div>
            ))}
          </dl>
        </div>
      </div>
      <section className="mt-8 text-white" aria-labelledby="about-book">
        <h2 id="about-book" className="slider-title mb-2">
          {intl.formatMessage(messages.about)}
        </h2>
        <div className="max-w-4xl space-y-3 text-gray-300">
          {(book.description ?? intl.formatMessage(messages.nodescription))
            .split(/\n{2,}/)
            .map((paragraph, index) => (
              <p key={index} className="whitespace-pre-line">
                {paragraph}
              </p>
            ))}
        </div>
      </section>
      {book.requests.length > 0 && (
        <section className="mt-8" aria-labelledby="book-requests">
          <h2 id="book-requests" className="slider-title mb-4">
            {intl.formatMessage(messages.requests)}
          </h2>
          {/* eslint-disable-next-line jsx-a11y/no-redundant-roles */}
          <ul role="list" className="space-y-4">
            {book.requests.map((request) => (
              <li key={request.id}>
                <BookRequestItem
                  request={request}
                  onChanged={() => mutate()}
                  hideBook
                />
              </li>
            ))}
          </ul>
        </section>
      )}
      {book.series
        .filter((series) => !!series.asin)
        .map((series) => (
          <SeriesBooks key={series.asin} asin={book.asin} series={series} />
        ))}
      <p className="mt-8">
        <Link href="/books" className="text-indigo-400 hover:underline">
          {intl.formatMessage(bookMessages.books)}
        </Link>
      </p>
    </>
  );
};

export default BookDetails;
