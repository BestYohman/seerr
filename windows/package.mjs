// Puts everything the installer needs into one folder, after `pnpm build`:
//   node windows/package.mjs <folder>
// It has to run on Windows for a package that runs on Windows, because some
// modules and the Node.js program itself are made for one system.
import { execSync } from 'node:child_process';
import {
  cpSync,
  existsSync,
  lstatSync,
  mkdirSync,
  readdirSync,
  readFileSync,
  realpathSync,
  renameSync,
  rmSync,
  writeFileSync,
} from 'node:fs';
import path from 'node:path';

const root = path.resolve(import.meta.dirname, '..');
const target = path.resolve(process.argv[2]);
const app = path.join(target, 'app');

rmSync(target, { recursive: true, force: true });
mkdirSync(app, { recursive: true });

const readPackage = (folder) =>
  JSON.parse(readFileSync(path.join(folder, 'package.json'), 'utf8'));

/** Folders in a node_modules folder that hold a package, with their scope. */
const listPackages = (modules) =>
  readdirSync(modules)
    .filter((name) => !name.startsWith('.'))
    .flatMap((name) =>
      name.startsWith('@')
        ? readdirSync(path.join(modules, name)).map((sub) => `${name}/${sub}`)
        : [name]
    );

// The build refers to some packages with links, which an installer cannot carry.
// They are written down here and made again by link.cjs.
const builtModules = path.join(root, '.next', 'node_modules');
const wanted = existsSync(builtModules)
  ? listPackages(builtModules)
      .filter((name) =>
        lstatSync(path.join(builtModules, name)).isSymbolicLink()
      )
      .map((name) => {
        const { name: module, version } = readPackage(
          realpathSync(path.join(builtModules, name))
        );
        return { link: name, module, version };
      })
  : [];

for (const name of [
  'dist',
  'public',
  'bin',
  'next.config.mjs',
  'package.json',
  'pnpm-lock.yaml',
  'seerr-api.yml',
]) {
  cpSync(path.join(root, name), path.join(app, name), { recursive: true });
}
cpSync(path.join(root, '.next'), path.join(app, '.next'), {
  recursive: true,
  filter: (source) => {
    const relative = path.relative(path.join(root, '.next'), source);
    return (
      !/^(?:cache|diagnostics|types|trace|trace-build|node_modules)(?:[\\/]|$)/.test(
        relative
      ) && !relative.endsWith('.map')
    );
  },
});
writeFileSync(
  path.join(app, 'committag.json'),
  JSON.stringify({ commitTag: process.env.COMMIT_TAG || 'local' })
);

// One flat folder of real files, as there would be without pnpm
execSync(
  'pnpm install --prod --frozen-lockfile --ignore-workspace --config.node-linker=hoisted',
  {
    cwd: app,
    stdio: 'inherit',
    env: { ...process.env, CI: 'true', CYPRESS_INSTALL_BINARY: '0' },
  }
);

// Only used while building
for (const name of [
  '@next/swc-win32-x64-msvc',
  '@next/swc-linux-x64-gnu',
  '@next/swc-linux-x64-musl',
  '@swc/core',
  '@swc/core-win32-x64-msvc',
  '@swc/core-linux-x64-gnu',
  '@swc/core-linux-x64-musl',
  'typescript',
  'ts-node',
  'ace-builds/src',
  'ace-builds/src-min',
  'ace-builds/src-noconflict',
  'country-flag-icons/react',
  'country-flag-icons/string',
  'country-flag-icons/1x1',
]) {
  rmSync(path.join(app, 'node_modules', name), {
    recursive: true,
    force: true,
  });
}
for (const name of ['bin', 'pnpm-lock.yaml']) {
  rmSync(path.join(app, name), { recursive: true, force: true });
}

const tidy = (folder) => {
  for (const entry of readdirSync(folder, { withFileTypes: true })) {
    const file = path.join(folder, entry.name);
    if (entry.name === '.bin' || entry.name.endsWith('.map')) {
      rmSync(file, { recursive: true, force: true });
    } else if (entry.isDirectory()) {
      tidy(file);
    }
  }
};
tidy(path.join(app, 'node_modules'));

const installed = [];
const collect = (modules) => {
  for (const name of listPackages(modules)) {
    const folder = path.join(modules, name);
    if (!existsSync(path.join(folder, 'package.json'))) {
      continue;
    }
    const { name: module, version } = readPackage(folder);
    installed.push({ folder, module, version });
    if (existsSync(path.join(folder, 'node_modules'))) {
      collect(path.join(folder, 'node_modules'));
    }
  }
};
collect(path.join(app, 'node_modules'));

const relativeToApp = (folder) =>
  path.relative(app, folder).split(path.sep).join('/');
const links = wanted.map(({ link, module, version }) => {
  const match = installed.find(
    (item) => item.module === module && item.version === version
  );
  if (!match) {
    throw new Error(`${module} ${version} is not in the package`);
  }
  return {
    link: `.next/node_modules/${link}`,
    target: relativeToApp(match.folder),
  };
});

// Most modules are only used by pages, which have them built in. Keep those that
// the server loads, with everything they depend on: far fewer files to install.
const keep = new Set();
const findModule = (name, from) => {
  for (
    let folder = from;
    folder.startsWith(app);
    folder = path.dirname(folder)
  ) {
    const found = path.join(folder, 'node_modules', name);
    if (existsSync(path.join(found, 'package.json'))) {
      return found;
    }
  }
};
const keepModule = (name, from) => {
  const folder = findModule(name, from);
  if (folder && !keep.has(folder)) {
    keep.add(folder);
    const { dependencies, optionalDependencies, peerDependencies } =
      readPackage(folder);
    for (const dependency of Object.keys({
      ...dependencies,
      ...optionalDependencies,
      ...peerDependencies,
    })) {
      keepModule(dependency, folder);
    }
  }
};

for (const name of ['next', 'react', 'react-dom']) {
  keepModule(name, app);
}
for (const { target: folder } of links) {
  keepModule(path.posix.relative('node_modules', folder), app);
}
for (const entry of readdirSync(path.join(app, 'dist'), {
  withFileTypes: true,
  recursive: true,
})) {
  if (entry.isFile() && entry.name.endsWith('.js')) {
    const code = readFileSync(path.join(entry.parentPath, entry.name), 'utf8');
    for (const [, name] of code.matchAll(
      /(?:require|import)\(["']((?:@[^/"']+\/)?[^./"'][^/"']*)/g
    )) {
      keepModule(name, app);
    }
  }
}

const dropped = installed.filter(
  ({ folder }) =>
    !keep.has(folder) &&
    ![...keep].some((kept) => kept.startsWith(folder + path.sep))
);
for (const { folder } of dropped) {
  rmSync(folder, { recursive: true, force: true });
}

// One module can be there dozens of times, inside each module that uses it.
// Keep one copy and link to it, if it would find the same modules from there.
const shared = path.join(app, 'node_modules', '.shared');
const copies = Map.groupBy(
  installed.filter(({ folder }) => keep.has(folder)),
  ({ module, version }) => `${module}@${version}`
);
for (const [id, group] of copies) {
  const nested = group.filter(({ folder }) =>
    path
      .relative(path.join(app, 'node_modules'), folder)
      .includes('node_modules')
  );
  const movable = nested.every(({ folder }) => {
    const { dependencies, optionalDependencies, peerDependencies } =
      readPackage(folder);
    return Object.keys({
      ...dependencies,
      ...optionalDependencies,
      ...peerDependencies,
    }).every((name) => findModule(name, folder) === findModule(name, app));
  });
  if (nested.length < 2 || !movable) {
    continue;
  }
  const single = path.join(shared, id);
  mkdirSync(path.dirname(single), { recursive: true });
  renameSync(nested[0].folder, single);
  for (const { folder } of nested) {
    rmSync(folder, { recursive: true, force: true });
    links.push({ link: relativeToApp(folder), target: relativeToApp(single) });
  }
}

// Documentation and type definitions
const trim = (folder) => {
  for (const entry of readdirSync(folder, { withFileTypes: true })) {
    const file = path.join(folder, entry.name);
    if (entry.isDirectory()) {
      trim(file);
    } else if (
      /\.(?:md|markdown|flow|tsbuildinfo|[cm]?ts|tsx)$/i.test(entry.name)
    ) {
      rmSync(file);
    }
  }
};
trim(path.join(app, 'node_modules'));

writeFileSync(path.join(app, 'links.json'), JSON.stringify(links, null, 2));

mkdirSync(path.join(target, 'node'));
cpSync(
  process.execPath,
  path.join(target, 'node', path.basename(process.execPath))
);
cpSync(
  path.join(root, 'windows', 'link.cjs'),
  path.join(target, 'app', 'link.cjs')
);
// eslint-disable-next-line no-console
console.log(
  `Packaged ${installed.length - dropped.length} modules and ${links.length} links, left out ${dropped.length} modules`
);
