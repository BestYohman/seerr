import useBookText from '@app/components/Books/useBookText';
import Badge from '@app/components/Common/Badge';
import { MediaStatus } from '@server/constants/media';
import type { BookResult } from '@server/interfaces/api/bookInterfaces';

const BookStatusBadge = ({ book }: { book: BookResult }) => {
  const text = useBookText().status(book);

  if (!text) {
    return null;
  }

  return (
    <Badge
      badgeType={
        book.status === MediaStatus.AVAILABLE
          ? 'success'
          : book.status === MediaStatus.PENDING
            ? 'warning'
            : 'primary'
      }
    >
      {text}
    </Badge>
  );
};

export default BookStatusBadge;
