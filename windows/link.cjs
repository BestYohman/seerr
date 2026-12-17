/* eslint-disable @typescript-eslint/no-require-imports */
// Makes the links the app was built with, see package.mjs. Run after installing.
const fs = require('node:fs');
const path = require('node:path');

for (const { link, target } of require('./links.json')) {
  const from = path.join(__dirname, link);
  fs.mkdirSync(path.dirname(from), { recursive: true });
  fs.rmSync(from, { recursive: true, force: true });
  // a junction, unlike a symbolic link, needs no special rights on Windows
  fs.symlinkSync(path.join(__dirname, target), from, 'junction');
}
