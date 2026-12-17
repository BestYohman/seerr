import AudiobookshelfAPI from '@server/api/audiobookshelf';
import ListenarrAPI from '@server/api/listenarr';
import bookLibrary from '@server/lib/books/library';
import bookSync from '@server/lib/books/sync';
import type { BookSettings } from '@server/lib/settings';
import { getSettings } from '@server/lib/settings';
import logger from '@server/logger';
import axios from 'axios';
import { Router } from 'express';
import { z } from 'zod';

const bookSettingsRoutes = Router();

const address = z
  .string()
  .trim()
  .transform((value) => value.replace(/\/+$/, ''))
  .refine(
    (value) => value === '' || /^https?:\/\/[^\s/]+/i.test(value),
    'An address starts with http:// or https://'
  );

const settingsSchema = z
  .object({
    listenarr: z.object({
      enabled: z.boolean(),
      url: address,
      apiKey: z.string().trim(),
      externalUrl: address,
      region: z.string().trim().default('us'),
      qualityProfileId: z.number().int().positive().nullish(),
      rootFolder: z.string(),
      searchNow: z.boolean(),
    }),
    audiobookshelf: z.object({
      enabled: z.boolean(),
      url: address,
      apiKey: z.string().trim(),
      externalUrl: address,
    }),
    autoApprove: z.boolean(),
    quota: z.object({
      quotaLimit: z.number().int().min(0),
      quotaDays: z.number().int().min(0),
    }),
  })
  .refine(
    ({ listenarr }) =>
      !listenarr.enabled || (!!listenarr.url && !!listenarr.apiKey),
    'Listenarr needs an address and an API key.'
  )
  .refine(
    ({ audiobookshelf }) =>
      !audiobookshelf.enabled ||
      (!!audiobookshelf.url && !!audiobookshelf.apiKey),
    'Audiobookshelf needs an address and an API key.'
  );

const connectionSchema = z.object({
  url: address.refine((value) => value !== '', 'The address is missing.'),
  apiKey: z.string().trim().min(1, 'The API key is missing.'),
});

/** Says what is wrong in words somebody can act on. */
const describeProblem = (name: string, e: unknown): string => {
  if (axios.isAxiosError(e)) {
    if (e.response?.status === 401 || e.response?.status === 403) {
      return `${name} answered, but did not accept the API key.`;
    }
    if (e.response) {
      return `${name} answered with error ${e.response.status}. Check the address.`;
    }
    return `Nothing answered at that address (${e.code ?? e.message}).`;
  }

  return e instanceof Error ? e.message : 'Something went wrong.';
};

bookSettingsRoutes.get('/', (_req, res) => {
  return res.status(200).json(getSettings().books);
});

bookSettingsRoutes.post('/', async (req, res, next) => {
  const parsed = settingsSchema.safeParse(req.body);

  if (!parsed.success) {
    return next({ status: 400, message: parsed.error.issues[0].message });
  }

  const settings = getSettings();
  const { listenarr, ...rest } = parsed.data;

  settings.books = {
    ...rest,
    listenarr: {
      ...listenarr,
      qualityProfileId: listenarr.qualityProfileId ?? undefined,
    },
  } satisfies BookSettings;
  await settings.save();

  bookLibrary.reset();
  bookSync.run();

  return res.status(200).json(settings.books);
});

bookSettingsRoutes.post('/listenarr/test', async (req, res, next) => {
  const parsed = connectionSchema.safeParse(req.body);

  if (!parsed.success) {
    return next({ status: 400, message: parsed.error.issues[0].message });
  }

  try {
    const listenarr = new ListenarrAPI({ ...parsed.data, region: 'us' });
    const [qualityProfiles, rootFolders] = await Promise.all([
      listenarr.getQualityProfiles(),
      listenarr.getRootFolders(),
    ]);

    return res.status(200).json({
      qualityProfiles: qualityProfiles.map(({ id, name, isDefault }) => ({
        id,
        name,
        isDefault: !!isDefault,
      })),
      rootFolders: rootFolders.map(({ id, name, path, isDefault }) => ({
        id,
        name: name ?? path,
        path,
        isDefault: !!isDefault,
      })),
    });
  } catch (e) {
    logger.error('Failed to test Listenarr', {
      label: 'Books',
      errorMessage: e.message,
    });
    return next({ status: 500, message: describeProblem('Listenarr', e) });
  }
});

bookSettingsRoutes.post('/audiobookshelf/test', async (req, res, next) => {
  const parsed = connectionSchema.safeParse(req.body);

  if (!parsed.success) {
    return next({ status: 400, message: parsed.error.issues[0].message });
  }

  try {
    const books = await new AudiobookshelfAPI(parsed.data).getAudiobooks();

    return res.status(200).json({ bookCount: books.length });
  } catch (e) {
    logger.error('Failed to test Audiobookshelf', {
      label: 'Books',
      errorMessage: e.message,
    });
    return next({ status: 500, message: describeProblem('Audiobookshelf', e) });
  }
});

export default bookSettingsRoutes;
