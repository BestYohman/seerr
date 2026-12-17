import BookItem from '@app/components/Books/BookItem';
import type { BookResult } from '@server/interfaces/api/bookInterfaces';

interface BookListProps {
  books: BookResult[];
  headingLevel?: 'h2' | 'h3';
  seriesAsin?: string;
  onRequested?: () => void;
}

const BookList = ({ books, ...itemProps }: BookListProps) => (
  // Safari forgets that a list without bullets is a list
  // eslint-disable-next-line jsx-a11y/no-redundant-roles
  <ul role="list" className="grid gap-4 lg:grid-cols-2 2xl:grid-cols-3">
    {books.map((book) => (
      <li key={book.asin}>
        <BookItem book={book} {...itemProps} />
      </li>
    ))}
  </ul>
);

export default BookList;
