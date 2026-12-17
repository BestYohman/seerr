import bookMessages from '@app/components/Books/messages';
import { MediaStatus } from '@server/constants/media';
import type { BookResult } from '@server/interfaces/api/bookInterfaces';
import { useCallback } from 'react';
import { useIntl } from 'react-intl';

/** The parts of a book's description that read the same everywhere. */
const useBookText = () => {
  const intl = useIntl();

  const list = useCallback(
    (names: string[]) => intl.formatList(names, { type: 'conjunction' }),
    [intl]
  );

  const length = useCallback(
    (minutes: number) =>
      intl
        .formatMessage(bookMessages.length, {
          hours: Math.floor(minutes / 60),
          minutes: Math.round(minutes % 60),
        })
        .trim(),
    [intl]
  );

  const status = useCallback(
    (book: BookResult): string | undefined => {
      if (book.similarCopyOnly) {
        return intl.formatMessage(bookMessages.similar);
      }
      switch (book.status) {
        case MediaStatus.AVAILABLE:
          return intl.formatMessage(bookMessages.available);
        case MediaStatus.PROCESSING:
          return book.download
            ? intl.formatMessage(bookMessages.downloading, {
                progress: book.download.progress,
              })
            : intl.formatMessage(bookMessages.processing);
        case MediaStatus.PENDING:
          return intl.formatMessage(bookMessages.requested);
        default:
          return undefined;
      }
    },
    [intl]
  );

  const series = useCallback(
    ({ name, position }: BookResult['series'][number]) =>
      position
        ? intl.formatMessage(bookMessages.seriesposition, {
            series: name,
            position,
          })
        : name,
    [intl]
  );

  return { list, length, status, series };
};

export default useBookText;
