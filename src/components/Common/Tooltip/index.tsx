import Button from '@app/components/Common/Button';
import Link from 'next/link';
import React from 'react';
import ReactDOM from 'react-dom';
import type { Config } from 'react-popper-tooltip';
import { usePopperTooltip } from 'react-popper-tooltip';

type TooltipProps = {
  content: React.ReactNode;
  children: React.ReactElement<any>;
  tooltipConfig?: Partial<Config>;
  className?: string;
};

const hasText = (node: React.ReactNode): boolean =>
  React.Children.toArray(node).some((child) =>
    React.isValidElement<{ children?: React.ReactNode }>(child)
      ? hasText(child.props.children)
      : typeof child === 'string' || typeof child === 'number'
  );

/**
 * A button with nothing but an icon is explained by its tooltip. Screen readers
 * do not get to see that, so it becomes the name of the button as well.
 */
const getLabel = (
  child: React.ReactElement<any>,
  content: React.ReactNode
): string | undefined =>
  typeof content === 'string' &&
  ['button', 'a', Button, Link].includes(child.type as string) &&
  !child.props['aria-label'] &&
  !hasText(child.props.children)
    ? content
    : undefined;

const Tooltip = ({
  children,
  content,
  tooltipConfig,
  className,
}: TooltipProps) => {
  const { getTooltipProps, setTooltipRef, setTriggerRef, visible } =
    usePopperTooltip({
      followCursor: true,
      offset: [-28, 6],
      placement: 'auto-end',
      ...tooltipConfig,
    });

  const tooltipStyle = [
    'z-50 text-sm absolute font-normal bg-gray-800 px-2 py-1 rounded border border-gray-600 shadow text-gray-100',
  ];

  if (className) {
    tooltipStyle.push(className);
  }

  const label = getLabel(children, content);

  return (
    <>
      {React.cloneElement(children, {
        ref: setTriggerRef,
        ...(label ? { 'aria-label': label } : {}),
      })}
      {visible &&
        content &&
        ReactDOM.createPortal(
          <div
            ref={setTooltipRef}
            {...getTooltipProps({
              className: tooltipStyle.join(' '),
            })}
          >
            {content}
          </div>,
          document.body
        )}
    </>
  );
};

export default Tooltip;
