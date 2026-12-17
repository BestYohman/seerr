import BookCover from '@app/components/Books/BookCover';
import BookRequestButton from '@app/components/Books/BookRequestButton';
import BookStatusBadge from '@app/components/Books/BookStatusBadge';
import bookMessages from '@app/components/Books/messages';
import useBookText from '@app/components/Books/useBookText';
import type { BookResult } from '@server/interfaces/api/bookInterfaces';
import Link from 'next/link';
import { useIntl } from 'react-intl';

interface BookItemProps {
  book: BookResult;
  /** One below the heading of the list this is in */
  headingLevel?: 'h2' | 'h3';
  /** The position in this series leads the line of details */
  seriesAsin?: string;
  onRequested?: () => void;
}

const BookItem = ({
  book,
  headingLevel: Heading = 'h3',
  seriesAsin,
  onRequested,
}: BookItemProps) => {
  const intl = useIntl();
  const text = useBookText();
  const series =
    book.series.find((item) => item.asin && item.asin === seriesAsin) ??
    book.series[0];
  const details = [
    series && text.series(series),
    book.runtimeMinutes && text.length(book.runtimeMinutes),
    book.releaseDate?.slice(0, 4),
    book.language && book.language.toLowerCase() !== 'english'
      ? book.language.charAt(0).toUpperCase() + book.language.slice(1)
      : undefined,
    book.abridged && intl.formatMessage(bookMessages.abridged),
  ].filter((detail): detail is string => !!detail);

  return (
    <div className="flex h-full gap-4 rounded-xl bg-gray-800 p-3 text-sm text-gray-300 shadow-md ring-1 ring-gray-700">
      <BookCover src={book.imageUrl} className="w-20 self-start sm:w-28" />
      <div className="flex min-w-0 flex-1 flex-col items-start gap-1">
        <Heading className="text-base font-bold leading-tight text-white sm:text-lg">
          <Link href={`/book/${book.asin}`} className="hover:underline">
            {book.title}
          </Link>
        </Heading>
        {book.subtitle && <p className="text-gray-400">{book.subtitle}</p>}
        {book.authors.length > 0 && (
          <p>
            {intl.formatMessage(bookMessages.by, {
              names: text.list(book.authors),
            })}
          </p>
        )}
        {book.narrators.length > 0 && (
          <p>
            {intl.formatMessage(bookMessages.narratedby, {
              names: text.list(book.narrators),
            })}
          </p>
        )}
        {details.length > 0 && (
          <p className="text-gray-400">{details.join(', ')}</p>
        )}
        <div className="mt-auto flex flex-wrap items-center gap-2 pt-1">
          <BookStatusBadge book={book} />
          <BookRequestButton book={book} onRequested={onRequested} />
        </div>
      </div>
    </div>
  );
};

export default BookItem;
