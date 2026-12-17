import assert from 'node:assert/strict';
import { describe, it } from 'node:test';

import type { MatchableBook } from './matching';
import { isSameBook } from './matching';

const book = (
  title: string,
  author: string | string[],
  more: Partial<MatchableBook> = {}
): MatchableBook => ({ title, authors: [author].flat(), ...more });

describe('isSameBook', () => {
  const same: [string, MatchableBook, MatchableBook][] = [
    [
      'the same title and author',
      book('Project Hail Mary', 'Andy Weir'),
      book('Project Hail Mary', 'Andy Weir'),
    ],
    [
      'other punctuation, case and article',
      book('The Hitchhiker’s Guide to the Galaxy', 'Douglas Adams'),
      book("hitchhiker's guide to the galaxy", 'Douglas Adams'),
    ],
    [
      'initials written differently',
      book('The Hobbit', 'J. R. R. Tolkien'),
      book('The Hobbit', 'J.R.R. Tolkien'),
    ],
    [
      'a subtitle that only decorates',
      book('The Martian: A Novel (Unabridged)', 'Andy Weir'),
      book('The Martian', 'Andy Weir'),
    ],
    [
      'the series in the title',
      book('Mistborn: The Final Empire', 'Brandon Sanderson', {
        series: ['Mistborn'],
      }),
      book('The Final Empire', 'Brandon Sanderson', {
        subtitle: 'Mistborn, Book 1',
      }),
    ],
    [
      'the number in the title',
      book("Harry Potter and the Sorcerer's Stone, Book 1", 'J.K. Rowling'),
      book("Harry Potter and the Sorcerer's Stone", 'J.K. Rowling'),
    ],
    [
      'a subtitle on one side',
      book('Sapiens', 'Yuval Noah Harari', {
        subtitle: 'A Brief History of Humankind',
      }),
      book('Sapiens: A Brief History of Humankind', 'Yuval Noah Harari'),
    ],
    [
      'accents',
      book('Les Misérables', 'Victor Hugo'),
      book('Les Miserables', 'Victor Hugo'),
    ],
    [
      'one of several authors',
      book('Good Omens', ['Terry Pratchett', 'Neil Gaiman']),
      book('Good Omens', 'Neil Gaiman'),
    ],
  ];

  for (const [name, a, b] of same) {
    it(`matches ${name}`, () => {
      assert.equal(isSameBook(a, b), true);
      assert.equal(isSameBook(b, a), true);
    });
  }

  const different: [string, MatchableBook, MatchableBook][] = [
    [
      'books that share the start of their title',
      book('Dune: House Atreides', 'Brian Herbert', { series: ['Dune'] }),
      book('Dune: The Butlerian Jihad', 'Brian Herbert', { series: ['Dune'] }),
    ],
    [
      'a later book and the first one',
      book('Dune Messiah', 'Frank Herbert', { series: ['Dune'] }),
      book('Dune', 'Frank Herbert', { series: ['Dune'] }),
    ],
    [
      'the same title by somebody else',
      book('The Stand', 'Stephen King'),
      book('The Stand', 'Brandon Sanderson'),
    ],
    [
      'numbered volumes',
      book('The Sandman: Act II', 'Neil Gaiman'),
      book('The Sandman: Act III', 'Neil Gaiman'),
    ],
    ['books without a title', book('', 'Andy Weir'), book('', 'Andy Weir')],
    ['books without an author', book('Emma', ''), book('Emma', '')],
  ];

  for (const [name, a, b] of different) {
    it(`tells apart ${name}`, () => {
      assert.equal(isSameBook(a, b), false);
      assert.equal(isSameBook(b, a), false);
    });
  }
});
