/**
 * Recognizing a book from its title and author, for copies that carry no ASIN.
 *
 * A wrong match hides a book somebody does not have, so only titles that are the
 * same once the usual decoration is gone count. "Dune: House Atreides" and
 * "Dune: The Butlerian Jihad" must stay different, so a subtitle is never simply
 * dropped.
 */
export interface MatchableBook {
  title?: string | null;
  subtitle?: string | null;
  authors: string[];
  series?: string[];
}

const DECORATION =
  /^(?:an?|the)? ?(?:novel|novella|memoir|thriller|mystery|romance|unabridged|abridged|audiobook|unabridged edition|a novel of .*|.* novel|.* mystery|.* thriller)$/;

const NUMBER_WORD =
  '(?:\\d+(?:\\.\\d+)?|one|two|three|four|five|six|seven|eight|nine|ten|[ivx]+)';
const SERIES_POSITION = new RegExp(
  `^(?:.* )?(?:book|bk|volume|vol|part|no|number) ${NUMBER_WORD}$`
);

const normalize = (value: string): string =>
  value
    .normalize('NFD')
    .replace(/[\u0300-\u036f]/g, '')
    .toLowerCase()
    .replace(/['’`]/g, '')
    .replace(/&/g, ' and ')
    .replace(/[^\p{L}\p{N}]+/gu, ' ')
    .trim();

const withoutArticle = (value: string): string =>
  value.replace(/^(?:the|an?) (?=.)/, '');

const isDecoration = (part: string, series: string[]): boolean => {
  const text = normalize(part);

  return (
    text === '' ||
    DECORATION.test(text) ||
    SERIES_POSITION.test(text) ||
    series.some((name) => {
      const seriesName = withoutArticle(normalize(name));
      return (
        seriesName !== '' &&
        [seriesName, `${seriesName} series`].includes(withoutArticle(text))
      );
    })
  );
};

/** The ways this book's title can be written, normalized for comparing. */
export const titleKeys = (book: MatchableBook): Set<string> => {
  const series = book.series ?? [];
  const keys = new Set<string>();
  const add = (parts: string[]) => {
    const key = withoutArticle(normalize(parts.join(' ')));
    if (key) {
      keys.add(key);
    }
  };
  const title = (book.title ?? '')
    // "(Unabridged)", "[Dramatized Adaptation]" and the like
    .replace(/[([]([^)\]]*)[)\]]/g, (whole, inner) =>
      isDecoration(inner, series) ? ' ' : whole
    );
  const parts = title
    .split(/\s*[:;]\s*|\s+[-–—]\s+|,\s+(?=(?:book|bk|vol|volume|part)\b)/i)
    .filter((part) => part.trim() !== '');

  if (parts.length === 0) {
    return keys;
  }

  const [first, ...rest] = parts;
  const meaningful = [
    first,
    ...rest.filter((part) => !isDecoration(part, series)),
  ];

  add(meaningful);

  // "Mistborn: The Final Empire" is also listed as "The Final Empire"
  if (meaningful.length > 1 && isDecoration(first, series)) {
    add(meaningful.slice(1));
  }

  const subtitle = book.subtitle ?? '';
  if (subtitle && !isDecoration(subtitle, series)) {
    add([...meaningful, subtitle]);
  }

  return keys;
};

const SUFFIX = /^(?:jr|sr|ii|iii|iv|phd|md)$/;

/** Last name and first initial, so "J.R.R. Tolkien" is "JRR Tolkien". */
export const authorKeys = (authors: string[]): Set<string> => {
  const keys = new Set<string>();

  for (const author of authors) {
    // Audible lists translators and such as "Name - translator"
    const [name, role] = author.split(/\s+[-–]\s+/);
    if (role && authors.length > 1) {
      continue;
    }
    const words = normalize(name)
      .split(' ')
      .filter((word) => word && !SUFFIX.test(word));

    if (words.length > 0) {
      keys.add(`${words[words.length - 1]} ${words[0][0]}`);
    }
  }

  return keys;
};

const overlaps = (a: Set<string>, b: Set<string>): boolean =>
  [...a].some((value) => b.has(value));

export const isSameBook = (a: MatchableBook, b: MatchableBook): boolean =>
  overlaps(authorKeys(a.authors), authorKeys(b.authors)) &&
  overlaps(titleKeys(a), titleKeys(b));
