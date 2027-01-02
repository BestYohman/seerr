// Seerr's own styles, for the pages this version writes. Build with tools/css.sh.
// eslint-disable-next-line @typescript-eslint/no-require-imports
const base = require('../tailwind.config.js');

module.exports = {
  ...base,
  content: ['./rust/src/**/*.rs', './rust/assets/*.js'],
};
