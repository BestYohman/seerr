import defineMessages from '@app/utils/defineMessages';

const bookMessages = defineMessages('components.Books', {
  books: 'Books',
  by: 'By {names}',
  narratedby: 'Narrated by {names}',
  length:
    '{hours, plural, =0 {} one {# hour} other {# hours}} {minutes, plural, =0 {} one {# minute} other {# minutes}}',
  abridged: 'Abridged',
  seriesposition: '{series}, book {position}',
  available: 'In your library',
  similar: 'You have a copy of this book',
  requested: 'Requested, waiting for approval',
  processing: 'Requested, looking for it',
  downloading: 'Downloading, {progress}%',
  listenarrdown: 'Books are not available right now.',
  audiobookshelfdown:
    'Audiobookshelf is not answering, so some books you already have may not be marked.',
});

export default bookMessages;
