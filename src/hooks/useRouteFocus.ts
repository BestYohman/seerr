import { announce } from '@app/utils/announce';
import { useRouter } from 'next/router';
import { useEffect } from 'react';

const MAIN_ID = 'main-content';
const STORAGE_KEY = 'route-focus';
const RETRY_MS = 100;
const MAX_WAIT_MS = 5000;

const pathOf = (url: string) => url.split(/[?#]/)[0];

const getMain = () =>
  document.getElementById(MAIN_ID) ??
  document.querySelector<HTMLElement>('main');

const focus = (element?: HTMLElement | null) => {
  if (element && !element.hasAttribute('tabindex') && element.tagName !== 'A') {
    element.tabIndex = -1;
  }
  element?.focus({ preventScroll: true });
};

/**
 * Moves the focus along when the page changes. Without this, keyboard and screen
 * reader users stay behind in the old page and have to find the new one.
 *
 * After going back, the link that was used to leave gets the focus again, so a
 * long list continues where it was left.
 */
const useRouteFocus = (): void => {
  const router = useRouter();

  useEffect(() => {
    let currentPath = pathOf(window.location.pathname);
    let isGoingBack = false;
    let timer: ReturnType<typeof setInterval> | undefined;

    const readLinks = (): Record<string, string> => {
      try {
        return JSON.parse(sessionStorage.getItem(STORAGE_KEY) ?? '{}');
      } catch {
        return {};
      }
    };

    const stop = () => clearInterval(timer);

    const onStart = () => {
      stop();
      const link = document.activeElement?.closest('a')?.getAttribute('href');

      if (isGoingBack || !link) {
        return;
      }
      try {
        sessionStorage.setItem(
          STORAGE_KEY,
          JSON.stringify({ ...readLinks(), [currentPath]: link })
        );
      } catch {
        // without storage, going back starts at the top of the page
      }
    };

    const onComplete = (url: string) => {
      const path = pathOf(url);
      const wasGoingBack = isGoingBack;
      const isSamePage = path === currentPath;
      isGoingBack = false;
      currentPath = path;

      const active = document.activeElement;
      if (
        isSamePage ||
        // typing in the search field changes the page underneath
        active instanceof HTMLInputElement ||
        active instanceof HTMLSelectElement
      ) {
        return;
      }

      focus(getMain());

      // The heading of the new page says where this is, but a page that is still
      // loading has none yet
      const link = wasGoingBack ? readLinks()[path] : undefined;
      const startedAt = Date.now();
      timer = setInterval(() => {
        const main = getMain();

        // somebody moved on already
        if (
          document.activeElement !== main &&
          document.activeElement !== document.body
        ) {
          return stop();
        }

        const isLate = Date.now() - startedAt > MAX_WAIT_MS;
        const target =
          (link &&
            [...(main?.querySelectorAll('a') ?? [])].find(
              (item) => item.getAttribute('href') === link
            )) ||
          (!link || isLate ? main?.querySelector('h1') : undefined);

        if (target) {
          focus(target);
          stop();
        } else if (isLate) {
          announce(document.title);
          stop();
        }
      }, RETRY_MS);
    };

    // A listener for popstate can run after the page has already changed
    router.beforePopState(() => {
      isGoingBack = true;
      return true;
    });
    router.events.on('routeChangeStart', onStart);
    router.events.on('routeChangeComplete', onComplete);

    return () => {
      stop();
      router.beforePopState(() => true);
      router.events.off('routeChangeStart', onStart);
      router.events.off('routeChangeComplete', onComplete);
    };
    // the router is another object after every change, but its events are not
    // eslint-disable-next-line react-hooks/exhaustive-deps
  }, [router.events]);
};

export default useRouteFocus;
