import { BookOpenIcon } from '@heroicons/react/24/outline';
import { useEffect, useState } from 'react';

interface BookCoverProps {
  src?: string;
  className?: string;
}

/** Only decoration: the title is always next to it. */
const BookCover = ({ src, className = '' }: BookCoverProps) => {
  const [isBroken, setBroken] = useState(false);

  useEffect(() => {
    setBroken(false);
  }, [src]);

  return (
    <div
      className={`flex aspect-square flex-shrink-0 items-center justify-center overflow-hidden rounded-md bg-gray-700 text-gray-400 ${className}`}
    >
      {src && !isBroken ? (
        // eslint-disable-next-line @next/next/no-img-element
        <img
          src={src}
          alt=""
          loading="lazy"
          className="h-full w-full object-cover"
          onError={() => setBroken(true)}
        />
      ) : (
        <BookOpenIcon className="h-1/2 w-1/2" aria-hidden="true" />
      )}
    </div>
  );
};

export default BookCover;
