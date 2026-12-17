import Button from '@app/components/Common/Button';
import useClickOutside from '@app/hooks/useClickOutside';
import { announce } from '@app/utils/announce';
import { forwardRef, useImperativeHandle, useRef, useState } from 'react';

interface ConfirmButtonProps {
  onClick: () => void;
  confirmText: React.ReactNode;
  className?: string;
  children: React.ReactNode;
}

const ConfirmButton = forwardRef<HTMLButtonElement, ConfirmButtonProps>(
  ({ onClick, children, confirmText, className }, parentRef) => {
    // The whole button: a press of a key is a click on the button itself, not on
    // the text inside
    const ref = useRef<HTMLButtonElement>(null);
    useClickOutside(ref, () => setIsClicked(false));
    useImperativeHandle(parentRef, () => ref.current as HTMLButtonElement);
    const [isClicked, setIsClicked] = useState(false);
    const confirmRef = useRef<HTMLDivElement>(null);
    return (
      <Button
        ref={ref}
        buttonType="danger"
        className={`relative overflow-hidden ${className}`}
        onClick={(e) => {
          e.preventDefault();

          if (!isClicked) {
            setIsClicked(true);
            announce(confirmRef.current?.textContent ?? '');
          } else {
            onClick();
          }
        }}
      >
        <div
          aria-hidden={isClicked}
          className={`relative inset-0 flex h-full w-full transform-gpu items-center justify-center transition duration-300 ${
            isClicked
              ? '-translate-y-full opacity-0'
              : 'translate-y-0 opacity-100'
          }`}
        >
          {children}
        </div>
        <div
          ref={confirmRef}
          aria-hidden={!isClicked}
          className={`absolute inset-0 flex h-full w-full transform-gpu items-center justify-center transition duration-300 ${
            isClicked
              ? 'translate-y-0 opacity-100'
              : 'translate-y-full opacity-0'
          }`}
        >
          {confirmText}
        </div>
      </Button>
    );
  }
);

ConfirmButton.displayName = 'ConfirmButton';

export default ConfirmButton;
