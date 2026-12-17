import BookCover from '@app/components/Books/BookCover';
import bookMessages from '@app/components/Books/messages';
import useBookText from '@app/components/Books/useBookText';
import Badge from '@app/components/Common/Badge';
import Button from '@app/components/Common/Button';
import ConfirmButton from '@app/components/Common/ConfirmButton';
import useToasts from '@app/hooks/useToasts';
import { Permission, useUser } from '@app/hooks/useUser';
import globalMessages from '@app/i18n/globalMessages';
import defineMessages from '@app/utils/defineMessages';
import {
  ArrowPathIcon,
  CheckIcon,
  TrashIcon,
  XMarkIcon,
} from '@heroicons/react/24/solid';
import { MediaRequestStatus, MediaStatus } from '@server/constants/media';
import type { BookRequestResult } from '@server/interfaces/api/bookInterfaces';
import axios from 'axios';
import Link from 'next/link';
import { useRef, useState } from 'react';
import { useIntl } from 'react-intl';
import { mutate } from 'swr';

const messages = defineMessages('components.Books.BookRequestItem', {
  requestedby: 'Requested by {user} on {date}',
  approvedby: 'Approved by {user}',
  declinedby: 'Declined by {user}',
  reason: 'What went wrong: {reason}',
  approve: 'Approve<hidden> {title}</hidden>',
  decline: 'Decline<hidden> {title}</hidden>',
  sendagain: 'Send Again<hidden> {title}</hidden>',
  deleterequest: 'Delete Request<hidden> for {title}</hidden>',
  cancelrequest: 'Cancel Request<hidden> for {title}</hidden>',
  gone: 'No longer in your library',
  approved: 'The request for {title} was approved.',
  declined: 'The request for {title} was declined.',
  sent: '{title} is being sent to Listenarr again.',
  deleted: 'The request for {title} was deleted.',
  error: 'That did not work.',
});

interface BookRequestItemProps {
  request: BookRequestResult;
  onChanged: () => Promise<unknown>;
  /** On the book's own page */
  hideBook?: boolean;
}

const BookRequestItem = ({
  request,
  onChanged,
  hideBook = false,
}: BookRequestItemProps) => {
  const intl = useIntl();
  const text = useBookText();
  const { addToast } = useToasts();
  const { user, hasPermission } = useUser();
  const itemRef = useRef<HTMLDivElement>(null);
  const [isBusy, setBusy] = useState(false);
  const { book } = request;
  const { title } = book;
  const isPending = request.status === MediaRequestStatus.PENDING;
  const canManage = hasPermission(Permission.MANAGE_REQUESTS);
  const canDelete =
    canManage || (isPending && request.requestedBy.id === user?.id);

  const hidden = (chunk: React.ReactNode) => (
    <span className="sr-only">{chunk}</span>
  );

  const change = async (
    action: 'approve' | 'decline' | 'delete',
    message: string
  ) => {
    setBusy(true);

    try {
      if (action === 'delete') {
        await axios.delete(`/api/v1/book/request/${request.id}`);
      } else {
        await axios.post(`/api/v1/book/request/${request.id}/${action}`);
      }
      addToast(message, { appearance: 'success', autoDismiss: true });
      mutate('/api/v1/book/request/count');
      // The button that was just used goes away, so the focus moves to the request,
      // or to the page when the request went away as well
      itemRef.current?.focus({ preventScroll: true });
      await onChanged();
      if (!itemRef.current?.isConnected) {
        document.getElementById('main-content')?.focus({ preventScroll: true });
      }
    } catch (e) {
      addToast(
        (axios.isAxiosError(e) && e.response?.data?.message) ||
          intl.formatMessage(messages.error),
        { appearance: 'error', autoDismiss: true }
      );
    } finally {
      setBusy(false);
    }
  };

  const status = (() => {
    switch (request.status) {
      case MediaRequestStatus.DECLINED:
        return {
          type: 'danger' as const,
          text: intl.formatMessage(globalMessages.declined),
        };
      case MediaRequestStatus.FAILED:
        return {
          type: 'danger' as const,
          text: intl.formatMessage(globalMessages.failed),
        };
      case MediaRequestStatus.COMPLETED:
        return book.status === MediaStatus.AVAILABLE
          ? {
              type: 'success' as const,
              text: intl.formatMessage(bookMessages.available),
            }
          : {
              type: 'default' as const,
              text: intl.formatMessage(messages.gone),
            };
      case MediaRequestStatus.PENDING:
        return {
          type: 'warning' as const,
          text: intl.formatMessage(bookMessages.requested),
        };
      default:
        return {
          type: 'primary' as const,
          text: book.download
            ? text.status(book)
            : intl.formatMessage(bookMessages.processing),
        };
    }
  })();

  return (
    <div
      ref={itemRef}
      tabIndex={-1}
      className="flex flex-col gap-4 rounded-xl bg-gray-800 p-3 text-sm text-gray-300 shadow-md ring-1 ring-gray-700 md:flex-row md:items-center"
    >
      <div className="flex min-w-0 flex-1 gap-4">
        {!hideBook && (
          <BookCover src={book.imageUrl} className="w-20 self-start" />
        )}
        <div className="flex min-w-0 flex-col items-start gap-1">
          {!hideBook && (
            <>
              <h2 className="text-base font-bold leading-tight text-white sm:text-lg">
                <Link href={`/book/${book.asin}`} className="hover:underline">
                  {title}
                </Link>
              </h2>
              <p>
                {intl.formatMessage(bookMessages.by, {
                  names: text.list(book.authors),
                })}
              </p>
            </>
          )}
          <Badge badgeType={status.type}>{status.text}</Badge>
          <p className="text-gray-400">
            {intl.formatMessage(messages.requestedby, {
              user: request.requestedBy.displayName,
              date: intl.formatDate(request.createdAt, {
                year: 'numeric',
                month: 'long',
                day: 'numeric',
              }),
            })}
            {request.modifiedBy && !isPending && (
              <>
                {'. '}
                {intl.formatMessage(
                  request.status === MediaRequestStatus.DECLINED
                    ? messages.declinedby
                    : messages.approvedby,
                  { user: request.modifiedBy.displayName }
                )}
              </>
            )}
          </p>
          {request.failureReason && (
            <p className="text-red-300">
              {intl.formatMessage(messages.reason, {
                reason: request.failureReason,
              })}
            </p>
          )}
        </div>
      </div>
      <div className="flex flex-wrap gap-2 md:justify-end">
        {canManage && isPending && (
          <>
            <Button
              buttonType="success"
              disabled={isBusy}
              onClick={() =>
                change(
                  'approve',
                  intl.formatMessage(messages.approved, { title })
                )
              }
            >
              <CheckIcon />
              <span>
                {intl.formatMessage(messages.approve, { title, hidden })}
              </span>
            </Button>
            <Button
              buttonType="danger"
              disabled={isBusy}
              onClick={() =>
                change(
                  'decline',
                  intl.formatMessage(messages.declined, { title })
                )
              }
            >
              <XMarkIcon />
              <span>
                {intl.formatMessage(messages.decline, { title, hidden })}
              </span>
            </Button>
          </>
        )}
        {canManage &&
          (request.status === MediaRequestStatus.FAILED ||
            request.status === MediaRequestStatus.APPROVED) && (
            <Button
              buttonType="primary"
              disabled={isBusy}
              onClick={() =>
                change('approve', intl.formatMessage(messages.sent, { title }))
              }
            >
              <ArrowPathIcon />
              <span>
                {intl.formatMessage(messages.sendagain, { title, hidden })}
              </span>
            </Button>
          )}
        {canDelete && (
          <ConfirmButton
            confirmText={intl.formatMessage(globalMessages.areyousure)}
            onClick={() =>
              change('delete', intl.formatMessage(messages.deleted, { title }))
            }
          >
            <TrashIcon />
            <span>
              {intl.formatMessage(
                canManage ? messages.deleterequest : messages.cancelrequest,
                { title, hidden }
              )}
            </span>
          </ConfirmButton>
        )}
      </div>
    </div>
  );
};

export default BookRequestItem;
