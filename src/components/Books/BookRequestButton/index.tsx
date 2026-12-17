import Button from '@app/components/Common/Button';
import Modal from '@app/components/Common/Modal';
import useToasts from '@app/hooks/useToasts';
import { Permission, useUser } from '@app/hooks/useUser';
import globalMessages from '@app/i18n/globalMessages';
import defineMessages from '@app/utils/defineMessages';
import { Transition } from '@headlessui/react';
import { ArrowDownTrayIcon, CheckIcon } from '@heroicons/react/24/outline';
import { MediaRequestStatus, MediaStatus } from '@server/constants/media';
import type {
  BookRequestResult,
  BookResult,
} from '@server/interfaces/api/bookInterfaces';
import axios from 'axios';
import { Fragment, useEffect, useState } from 'react';
import { useIntl } from 'react-intl';
import { mutate } from 'swr';

const messages = defineMessages('components.Books.BookRequestButton', {
  request: 'Request<hidden> {title}</hidden>',
  requested: 'Requested<hidden> {title}</hidden>',
  requestanyway: 'Request This Recording',
  alreadytitle: 'You Already Have This Book',
  alreadytext:
    'A copy of {title} by {authors} is in your library. It may be read by somebody else or be another edition. Do you want this recording as well?',
  approved: '{title} was requested and is on its way to the library.',
  pending: '{title} was requested. Somebody needs to approve it first.',
  failed: '{title} could not be requested.',
});

interface BookRequestButtonProps {
  book: BookResult;
  onRequested?: (request: BookRequestResult) => void;
  className?: string;
}

/** Nothing at all for people who cannot request this book. */
const BookRequestButton = ({
  book,
  onRequested,
  className,
}: BookRequestButtonProps) => {
  const intl = useIntl();
  const { addToast } = useToasts();
  const { hasPermission } = useUser();
  const [isSending, setSending] = useState(false);
  const [isDone, setDone] = useState(false);
  const [showConfirm, setShowConfirm] = useState(false);

  // Also when the request was taken back
  const isWaiting =
    book.status === MediaStatus.PENDING ||
    book.status === MediaStatus.PROCESSING;

  useEffect(() => {
    return () => setDone(false);
  }, [book.asin]);

  useEffect(() => {
    if (isWaiting) {
      return () => setDone(false);
    }
  }, [isWaiting]);

  const canRequest =
    hasPermission([Permission.REQUEST, Permission.REQUEST_BOOK], {
      type: 'or',
    }) &&
    (book.similarCopyOnly ||
      book.status === MediaStatus.UNKNOWN ||
      book.status === MediaStatus.DELETED);

  // The button stays after a request was made. Removing it would drop keyboard
  // and screen reader users back at the top of the page.
  if (!canRequest && !isDone) {
    return null;
  }

  const sendRequest = async () => {
    setSending(true);

    try {
      const { data } = await axios.post<BookRequestResult>(
        '/api/v1/book/request',
        { asin: book.asin, anotherRecording: !!book.similarCopyOnly }
      );

      setDone(true);
      addToast(
        intl.formatMessage(
          data.status === MediaRequestStatus.PENDING
            ? messages.pending
            : messages.approved,
          { title: book.title }
        ),
        { appearance: 'success', autoDismiss: true }
      );
      mutate('/api/v1/book/request/count');
      onRequested?.(data);
    } catch (e) {
      const reason = axios.isAxiosError(e)
        ? (e.response?.data?.message as string | undefined)
        : undefined;

      addToast(
        [
          intl.formatMessage(messages.failed, { title: book.title }),
          reason ?? '',
        ].join(' '),
        { appearance: 'error', autoDismiss: true }
      );
    } finally {
      setSending(false);
      setShowConfirm(false);
    }
  };

  return (
    <>
      <Transition
        as={Fragment}
        show={showConfirm}
        enter="transition-opacity duration-300"
        enterFrom="opacity-0"
        enterTo="opacity-100"
        leave="transition-opacity duration-300"
        leaveFrom="opacity-100"
        leaveTo="opacity-0"
      >
        <Modal
          title={intl.formatMessage(messages.alreadytitle)}
          onCancel={() => setShowConfirm(false)}
          onOk={sendRequest}
          okText={intl.formatMessage(messages.requestanyway)}
          okDisabled={isSending}
          cancelText={intl.formatMessage(globalMessages.cancel)}
        >
          {intl.formatMessage(messages.alreadytext, {
            title: book.title,
            authors: intl.formatList(book.authors),
          })}
        </Modal>
      </Transition>
      <Button
        buttonType={isDone ? 'default' : 'primary'}
        className={`${className ?? ''} ${
          isSending || isDone ? 'cursor-default opacity-70' : ''
        }`}
        aria-disabled={isSending || isDone}
        onClick={() => {
          if (isSending || isDone) {
            return;
          }
          if (book.similarCopyOnly) {
            setShowConfirm(true);
          } else {
            sendRequest();
          }
        }}
      >
        {isDone ? <CheckIcon /> : <ArrowDownTrayIcon />}
        <span>
          {intl.formatMessage(isDone ? messages.requested : messages.request, {
            title: book.title,
            hidden: (text: React.ReactNode) => (
              <span className="sr-only">{text}</span>
            ),
          })}
        </span>
      </Button>
    </>
  );
};

export default BookRequestButton;
