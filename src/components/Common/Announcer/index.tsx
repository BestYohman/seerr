import { setAnnounceListener } from '@app/utils/announce';
import { useEffect, useState } from 'react';

// Screen readers only notice text that changes in a region they already know, and
// skip a message that is the same as the one before
const CLEAR_MS = 100;

/** The place `announce` writes to. It has to be there before the first message. */
const Announcer = () => {
  const [polite, setPolite] = useState('');
  const [urgent, setUrgent] = useState('');

  useEffect(() => {
    const queues: Record<'polite' | 'urgent', string[]> = {
      polite: [],
      urgent: [],
    };
    const timers: Partial<
      Record<'polite' | 'urgent', ReturnType<typeof setTimeout>>
    > = {};

    setAnnounceListener((message, isUrgent) => {
      const kind = isUrgent ? 'urgent' : 'polite';
      const setText = isUrgent ? setUrgent : setPolite;

      // messages that come together are read together
      queues[kind].push(message);
      setText('');
      clearTimeout(timers[kind]);
      timers[kind] = setTimeout(() => {
        setText(queues[kind].join(' '));
        queues[kind] = [];
      }, CLEAR_MS);
    });

    return () => {
      setAnnounceListener(undefined);
      clearTimeout(timers.polite);
      clearTimeout(timers.urgent);
    };
  }, []);

  return (
    <>
      <div className="sr-only" role="status" data-testid="announcer">
        {polite}
      </div>
      <div className="sr-only" role="alert">
        {urgent}
      </div>
    </>
  );
};

export default Announcer;
