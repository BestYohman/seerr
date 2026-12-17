type Listener = (message: string, urgent: boolean) => void;

let listener: Listener | undefined;

/**
 * Has a screen reader say something that happened away from where the user is,
 * such as a list that finished loading. Does nothing for everybody else.
 *
 * @param urgent Interrupts what is being read, for things that went wrong
 */
export const announce = (message: string, urgent = false): void => {
  if (message.trim()) {
    listener?.(message.trim(), urgent);
  }
};

export const setAnnounceListener = (next?: Listener): void => {
  listener = next;
};
