-- Seerr's Postgres migrations, as TypeORM runs them on a new database (recorded
-- from server/migration/postgres). Each section is one migration.

-- @migration InitialMigration1734786061496
CREATE TABLE "blacklist" ("id" SERIAL NOT NULL, "mediaType" character varying NOT NULL, "title" character varying, "tmdbId" integer NOT NULL, "createdAt" TIMESTAMP NOT NULL DEFAULT now(), "userId" integer, "mediaId" integer, CONSTRAINT "UQ_6bbafa28411e6046421991ea21c" UNIQUE ("tmdbId"), CONSTRAINT "REL_62b7ade94540f9f8d8bede54b9" UNIQUE ("mediaId"), CONSTRAINT "PK_04dc42a96bf0914cda31b579702" PRIMARY KEY ("id"));
CREATE INDEX "IDX_6bbafa28411e6046421991ea21" ON "blacklist" ("tmdbId");
CREATE TABLE "season_request" ("id" SERIAL NOT NULL, "seasonNumber" integer NOT NULL, "status" integer NOT NULL DEFAULT '1', "createdAt" TIMESTAMP NOT NULL DEFAULT now(), "updatedAt" TIMESTAMP NOT NULL DEFAULT now(), "requestId" integer, CONSTRAINT "PK_4811e502081543bf620f1fa4328" PRIMARY KEY ("id"));
CREATE TABLE "media_request" ("id" SERIAL NOT NULL, "status" integer NOT NULL, "createdAt" TIMESTAMP NOT NULL DEFAULT now(), "updatedAt" TIMESTAMP NOT NULL DEFAULT now(), "type" character varying NOT NULL, "is4k" boolean NOT NULL DEFAULT false, "serverId" integer, "profileId" integer, "rootFolder" character varying, "languageProfileId" integer, "tags" text, "isAutoRequest" boolean NOT NULL DEFAULT false, "mediaId" integer NOT NULL, "requestedById" integer, "modifiedById" integer, CONSTRAINT "PK_f8334500e8e12db87536558c66c" PRIMARY KEY ("id"));
CREATE TABLE "season" ("id" SERIAL NOT NULL, "seasonNumber" integer NOT NULL, "status" integer NOT NULL DEFAULT '1', "status4k" integer NOT NULL DEFAULT '1', "createdAt" TIMESTAMP NOT NULL DEFAULT now(), "updatedAt" TIMESTAMP NOT NULL DEFAULT now(), "mediaId" integer NOT NULL, CONSTRAINT "PK_8ac0d081dbdb7ab02d166bcda9f" PRIMARY KEY ("id"));
CREATE TABLE "media" ("id" SERIAL NOT NULL, "mediaType" character varying NOT NULL, "tmdbId" integer NOT NULL, "tvdbId" integer, "imdbId" character varying, "status" integer NOT NULL DEFAULT '1', "status4k" integer NOT NULL DEFAULT '1', "createdAt" TIMESTAMP NOT NULL DEFAULT now(), "updatedAt" TIMESTAMP NOT NULL DEFAULT now(), "lastSeasonChange" TIMESTAMP WITH TIME ZONE NOT NULL DEFAULT now(), "mediaAddedAt" TIMESTAMP WITH TIME ZONE DEFAULT now(), "serviceId" integer, "serviceId4k" integer, "externalServiceId" integer, "externalServiceId4k" integer, "externalServiceSlug" character varying, "externalServiceSlug4k" character varying, "ratingKey" character varying, "ratingKey4k" character varying, "jellyfinMediaId" character varying, "jellyfinMediaId4k" character varying, CONSTRAINT "UQ_41a289eb1fa489c1bc6f38d9c3c" UNIQUE ("tvdbId"), CONSTRAINT "PK_f4e0fcac36e050de337b670d8bd" PRIMARY KEY ("id"));
CREATE INDEX "IDX_7157aad07c73f6a6ae3bbd5ef5" ON "media" ("tmdbId");
CREATE INDEX "IDX_41a289eb1fa489c1bc6f38d9c3" ON "media" ("tvdbId");
CREATE INDEX "IDX_7ff2d11f6a83cb52386eaebe74" ON "media" ("imdbId");
CREATE TABLE "watchlist" ("id" SERIAL NOT NULL, "ratingKey" character varying NOT NULL, "mediaType" character varying NOT NULL, "title" character varying NOT NULL, "tmdbId" integer NOT NULL, "createdAt" TIMESTAMP NOT NULL DEFAULT now(), "updatedAt" TIMESTAMP NOT NULL DEFAULT now(), "requestedById" integer, "mediaId" integer NOT NULL, CONSTRAINT "UNIQUE_USER_DB" UNIQUE ("tmdbId", "requestedById"), CONSTRAINT "PK_0c8c0dbcc8d379117138e71ad5b" PRIMARY KEY ("id"));
CREATE INDEX "IDX_939f205946256cc0d2a1ac51a8" ON "watchlist" ("tmdbId");
CREATE TABLE "user_push_subscription" ("id" SERIAL NOT NULL, "endpoint" character varying NOT NULL, "p256dh" character varying NOT NULL, "auth" character varying NOT NULL, "userId" integer, CONSTRAINT "UQ_f90ab5a4ed54905a4bb51a7148b" UNIQUE ("auth"), CONSTRAINT "PK_397020e7be9a4086cc798e0bb63" PRIMARY KEY ("id"));
CREATE TABLE "user_settings" ("id" SERIAL NOT NULL, "locale" character varying NOT NULL DEFAULT '', "discoverRegion" character varying, "streamingRegion" character varying, "originalLanguage" character varying, "pgpKey" character varying, "discordId" character varying, "pushbulletAccessToken" character varying, "pushoverApplicationToken" character varying, "pushoverUserKey" character varying, "pushoverSound" character varying, "telegramChatId" character varying, "telegramSendSilently" boolean, "watchlistSyncMovies" boolean, "watchlistSyncTv" boolean, "notificationTypes" text, "userId" integer, CONSTRAINT "REL_986a2b6d3c05eb4091bb8066f7" UNIQUE ("userId"), CONSTRAINT "PK_00f004f5922a0744d174530d639" PRIMARY KEY ("id"));
CREATE TABLE "user" ("id" SERIAL NOT NULL, "email" character varying NOT NULL, "plexUsername" character varying, "jellyfinUsername" character varying, "username" character varying, "password" character varying, "resetPasswordGuid" character varying, "recoveryLinkExpirationDate" date, "userType" integer NOT NULL DEFAULT '1', "plexId" integer, "jellyfinUserId" character varying, "jellyfinDeviceId" character varying, "jellyfinAuthToken" character varying, "plexToken" character varying, "permissions" integer NOT NULL DEFAULT '0', "avatar" character varying NOT NULL, "movieQuotaLimit" integer, "movieQuotaDays" integer, "tvQuotaLimit" integer, "tvQuotaDays" integer, "createdAt" TIMESTAMP NOT NULL DEFAULT now(), "updatedAt" TIMESTAMP NOT NULL DEFAULT now(), CONSTRAINT "UQ_e12875dfb3b1d92d7d7c5377e22" UNIQUE ("email"), CONSTRAINT "PK_cace4a159ff9f2512dd42373760" PRIMARY KEY ("id"));
CREATE TABLE "issue_comment" ("id" SERIAL NOT NULL, "message" text NOT NULL, "createdAt" TIMESTAMP NOT NULL DEFAULT now(), "updatedAt" TIMESTAMP NOT NULL DEFAULT now(), "userId" integer, "issueId" integer, CONSTRAINT "PK_2ad05784e2ae661fa409e5e0248" PRIMARY KEY ("id"));
CREATE TABLE "issue" ("id" SERIAL NOT NULL, "issueType" integer NOT NULL, "status" integer NOT NULL DEFAULT '1', "problemSeason" integer NOT NULL DEFAULT '0', "problemEpisode" integer NOT NULL DEFAULT '0', "createdAt" TIMESTAMP NOT NULL DEFAULT now(), "updatedAt" TIMESTAMP NOT NULL DEFAULT now(), "mediaId" integer, "createdById" integer, "modifiedById" integer, CONSTRAINT "PK_f80e086c249b9f3f3ff2fd321b7" PRIMARY KEY ("id"));
CREATE TABLE "discover_slider" ("id" SERIAL NOT NULL, "type" integer NOT NULL, "order" integer NOT NULL, "isBuiltIn" boolean NOT NULL DEFAULT false, "enabled" boolean NOT NULL DEFAULT true, "title" character varying, "data" character varying, "createdAt" TIMESTAMP NOT NULL DEFAULT now(), "updatedAt" TIMESTAMP NOT NULL DEFAULT now(), CONSTRAINT "PK_20a71a098d04bae448e4d51db23" PRIMARY KEY ("id"));
CREATE TABLE "session" ("expiredAt" bigint NOT NULL, "id" character varying(255) NOT NULL, "json" text NOT NULL, CONSTRAINT "PK_f55da76ac1c3ac420f444d2ff11" PRIMARY KEY ("id"));
CREATE INDEX "IDX_28c5d1d16da7908c97c9bc2f74" ON "session" ("expiredAt");
ALTER TABLE "blacklist" ADD CONSTRAINT "FK_53c1ab62c3e5875bc3ac474823e" FOREIGN KEY ("userId") REFERENCES "user"("id") ON DELETE NO ACTION ON UPDATE NO ACTION;
ALTER TABLE "blacklist" ADD CONSTRAINT "FK_62b7ade94540f9f8d8bede54b99" FOREIGN KEY ("mediaId") REFERENCES "media"("id") ON DELETE CASCADE ON UPDATE NO ACTION;
ALTER TABLE "season_request" ADD CONSTRAINT "FK_6f14737e346d6b27d8e50d2157a" FOREIGN KEY ("requestId") REFERENCES "media_request"("id") ON DELETE CASCADE ON UPDATE NO ACTION;
ALTER TABLE "media_request" ADD CONSTRAINT "FK_a1aa713f41c99e9d10c48da75a0" FOREIGN KEY ("mediaId") REFERENCES "media"("id") ON DELETE CASCADE ON UPDATE NO ACTION;
ALTER TABLE "media_request" ADD CONSTRAINT "FK_6997bee94720f1ecb7f31137095" FOREIGN KEY ("requestedById") REFERENCES "user"("id") ON DELETE CASCADE ON UPDATE NO ACTION;
ALTER TABLE "media_request" ADD CONSTRAINT "FK_f4fc4efa14c3ba2b29c4525fa15" FOREIGN KEY ("modifiedById") REFERENCES "user"("id") ON DELETE SET NULL ON UPDATE NO ACTION;
ALTER TABLE "season" ADD CONSTRAINT "FK_087099b39600be695591da9a49c" FOREIGN KEY ("mediaId") REFERENCES "media"("id") ON DELETE CASCADE ON UPDATE NO ACTION;
ALTER TABLE "watchlist" ADD CONSTRAINT "FK_ae34e6b153a90672eb9dc4857d7" FOREIGN KEY ("requestedById") REFERENCES "user"("id") ON DELETE CASCADE ON UPDATE NO ACTION;
ALTER TABLE "watchlist" ADD CONSTRAINT "FK_6641da8d831b93dfcb429f8b8bc" FOREIGN KEY ("mediaId") REFERENCES "media"("id") ON DELETE CASCADE ON UPDATE NO ACTION;
ALTER TABLE "user_push_subscription" ADD CONSTRAINT "FK_03f7958328e311761b0de675fbe" FOREIGN KEY ("userId") REFERENCES "user"("id") ON DELETE CASCADE ON UPDATE NO ACTION;
ALTER TABLE "user_settings" ADD CONSTRAINT "FK_986a2b6d3c05eb4091bb8066f78" FOREIGN KEY ("userId") REFERENCES "user"("id") ON DELETE CASCADE ON UPDATE NO ACTION;
ALTER TABLE "issue_comment" ADD CONSTRAINT "FK_707b033c2d0653f75213614789d" FOREIGN KEY ("userId") REFERENCES "user"("id") ON DELETE CASCADE ON UPDATE NO ACTION;
ALTER TABLE "issue_comment" ADD CONSTRAINT "FK_180710fead1c94ca499c57a7d42" FOREIGN KEY ("issueId") REFERENCES "issue"("id") ON DELETE CASCADE ON UPDATE NO ACTION;
ALTER TABLE "issue" ADD CONSTRAINT "FK_276e20d053f3cff1645803c95d8" FOREIGN KEY ("mediaId") REFERENCES "media"("id") ON DELETE CASCADE ON UPDATE NO ACTION;
ALTER TABLE "issue" ADD CONSTRAINT "FK_10b17b49d1ee77e7184216001e0" FOREIGN KEY ("createdById") REFERENCES "user"("id") ON DELETE CASCADE ON UPDATE NO ACTION;
ALTER TABLE "issue" ADD CONSTRAINT "FK_da88a1019c850d1a7b143ca02e5" FOREIGN KEY ("modifiedById") REFERENCES "user"("id") ON DELETE CASCADE ON UPDATE NO ACTION;
-- @migration AddTelegramMessageThreadId1734786596045
ALTER TABLE "user_settings" ADD "telegramMessageThreadId" character varying;
-- @migration AddOverrideRules1734805738349
CREATE TABLE "override_rule" ("id" SERIAL NOT NULL, "radarrServiceId" integer, "sonarrServiceId" integer, "users" character varying, "genre" character varying, "language" character varying, "keywords" character varying, "profileId" integer, "rootFolder" character varying, "tags" character varying, "createdAt" TIMESTAMP NOT NULL DEFAULT now(), "updatedAt" TIMESTAMP NOT NULL DEFAULT now(), CONSTRAINT "PK_657f810c7b20a4fce45aee8f182" PRIMARY KEY ("id"));
-- @migration FixNullFields1734809898562
ALTER TABLE "watchlist" DROP CONSTRAINT "FK_6641da8d831b93dfcb429f8b8bc";
ALTER TABLE "watchlist" ALTER COLUMN "mediaId" DROP NOT NULL;
ALTER TABLE "media_request" DROP CONSTRAINT "FK_a1aa713f41c99e9d10c48da75a0";
ALTER TABLE "media_request" ALTER COLUMN "mediaId" DROP NOT NULL;
ALTER TABLE "season" DROP CONSTRAINT "FK_087099b39600be695591da9a49c";
ALTER TABLE "season" ALTER COLUMN "mediaId" DROP NOT NULL;
ALTER TABLE "watchlist" ADD CONSTRAINT "FK_6641da8d831b93dfcb429f8b8bc" FOREIGN KEY ("mediaId") REFERENCES "media"("id") ON DELETE CASCADE ON UPDATE NO ACTION;
ALTER TABLE "media_request" ADD CONSTRAINT "FK_a1aa713f41c99e9d10c48da75a0" FOREIGN KEY ("mediaId") REFERENCES "media"("id") ON DELETE CASCADE ON UPDATE NO ACTION;
ALTER TABLE "season" ADD CONSTRAINT "FK_087099b39600be695591da9a49c" FOREIGN KEY ("mediaId") REFERENCES "media"("id") ON DELETE CASCADE ON UPDATE NO ACTION;
-- @migration AddBlacklistTagsColumn1737320080282
ALTER TABLE "blacklist" ADD blacklistedTags character varying;
-- @migration UpdateWebPush1743023615532
ALTER TABLE "user_push_subscription" ADD "userAgent" character varying;
ALTER TABLE "user_push_subscription" ADD "createdAt" TIMESTAMP DEFAULT now();
ALTER TABLE "user_push_subscription" DROP CONSTRAINT "UQ_f90ab5a4ed54905a4bb51a7148b";
-- @migration AddUserAvatarCacheFields1743107707465
ALTER TABLE "user" ADD "avatarETag" character varying;
ALTER TABLE "user" ADD "avatarVersion" character varying;
-- @migration UpdateWebPush1745492376568
ALTER TABLE "blacklist" RENAME COLUMN "blacklistedtags" TO "blacklistedTags";
-- @migration FixIssueTimestamps1746811308203
ALTER TABLE "watchlist"
        ALTER COLUMN "createdAt" TYPE TIMESTAMP WITH TIME ZONE
        USING "createdAt" AT TIME ZONE 'UTC';
ALTER TABLE "watchlist"
        ALTER COLUMN "updatedAt" TYPE TIMESTAMP WITH TIME ZONE
        USING "updatedAt" AT TIME ZONE 'UTC';
ALTER TABLE "override_rule"
        ALTER COLUMN "createdAt" TYPE TIMESTAMP WITH TIME ZONE
        USING "createdAt" AT TIME ZONE 'UTC';
ALTER TABLE "override_rule"
        ALTER COLUMN "updatedAt" TYPE TIMESTAMP WITH TIME ZONE
        USING "updatedAt" AT TIME ZONE 'UTC';
ALTER TABLE "season_request"
        ALTER COLUMN "createdAt" TYPE TIMESTAMP WITH TIME ZONE
        USING "createdAt" AT TIME ZONE 'UTC';
ALTER TABLE "season_request"
        ALTER COLUMN "updatedAt" TYPE TIMESTAMP WITH TIME ZONE
        USING "updatedAt" AT TIME ZONE 'UTC';
ALTER TABLE "media_request"
        ALTER COLUMN "createdAt" TYPE TIMESTAMP WITH TIME ZONE
        USING "createdAt" AT TIME ZONE 'UTC';
ALTER TABLE "media_request"
        ALTER COLUMN "updatedAt" TYPE TIMESTAMP WITH TIME ZONE
        USING "updatedAt" AT TIME ZONE 'UTC';
ALTER TABLE "user_push_subscription"
        ALTER COLUMN "createdAt" TYPE TIMESTAMP WITH TIME ZONE
        USING "createdAt" AT TIME ZONE 'UTC';
ALTER TABLE "user"
        ALTER COLUMN "createdAt" TYPE TIMESTAMP WITH TIME ZONE
        USING "createdAt" AT TIME ZONE 'UTC';
ALTER TABLE "user"
        ALTER COLUMN "updatedAt" TYPE TIMESTAMP WITH TIME ZONE
        USING "updatedAt" AT TIME ZONE 'UTC';
ALTER TABLE "blacklist"
        ALTER COLUMN "createdAt" TYPE TIMESTAMP WITH TIME ZONE
        USING "createdAt" AT TIME ZONE 'UTC';
ALTER TABLE "season"
        ALTER COLUMN "createdAt" TYPE TIMESTAMP WITH TIME ZONE
        USING "createdAt" AT TIME ZONE 'UTC';
ALTER TABLE "season"
        ALTER COLUMN "updatedAt" TYPE TIMESTAMP WITH TIME ZONE
        USING "updatedAt" AT TIME ZONE 'UTC';
ALTER TABLE "media"
        ALTER COLUMN "createdAt" TYPE TIMESTAMP WITH TIME ZONE
        USING "createdAt" AT TIME ZONE 'UTC';
ALTER TABLE "media"
        ALTER COLUMN "updatedAt" TYPE TIMESTAMP WITH TIME ZONE
        USING "updatedAt" AT TIME ZONE 'UTC';
ALTER TABLE "issue"
        ALTER COLUMN "createdAt" TYPE TIMESTAMP WITH TIME ZONE
        USING "createdAt" AT TIME ZONE 'UTC';
ALTER TABLE "issue"
        ALTER COLUMN "updatedAt" TYPE TIMESTAMP WITH TIME ZONE
        USING "updatedAt" AT TIME ZONE 'UTC';
ALTER TABLE "issue_comment"
        ALTER COLUMN "createdAt" TYPE TIMESTAMP WITH TIME ZONE
        USING "createdAt" AT TIME ZONE 'UTC';
ALTER TABLE "issue_comment"
        ALTER COLUMN "updatedAt" TYPE TIMESTAMP WITH TIME ZONE
        USING "updatedAt" AT TIME ZONE 'UTC';
ALTER TABLE "discover_slider"
        ALTER COLUMN "createdAt" TYPE TIMESTAMP WITH TIME ZONE
        USING "createdAt" AT TIME ZONE 'UTC';
ALTER TABLE "discover_slider"
        ALTER COLUMN "updatedAt" TYPE TIMESTAMP WITH TIME ZONE
        USING "updatedAt" AT TIME ZONE 'UTC';
-- @migration AddUniqueConstraintToPushSubscription1765233385034
DELETE FROM "user_push_subscription"
      WHERE id NOT IN (
        SELECT MAX(id)
        FROM "user_push_subscription"
        GROUP BY "endpoint", "userId"
      );
ALTER TABLE "user_push_subscription" ADD CONSTRAINT "UQ_6427d07d9a171a3a1ab87480005" UNIQUE ("endpoint", "userId");
-- @migration AddPerformanceIndexes1770627987304
CREATE INDEX "IDX_4c696e8ed36ae34fe18abe59d2" ON "media_request" ("status");
CREATE INDEX "IDX_c730c2d67f271a372c39a07b7e" ON "media" ("status");
CREATE INDEX "IDX_5d6218de4f547909391a5c1347" ON "media" ("status4k");
CREATE INDEX "IDX_f8233358694d1677a67899b90a" ON "media" ("tmdbId", "mediaType");
-- @migration RenameBlacklistToBlocklist1771080196816
ALTER TABLE "blacklist" RENAME TO "blocklist";
ALTER TABLE "blocklist" RENAME COLUMN "blacklistedTags" TO "blocklistedTags";
-- @migration AddForeignKeyIndexes1771259406751
ALTER TABLE "blocklist" DROP CONSTRAINT "FK_53c1ab62c3e5875bc3ac474823e";
ALTER TABLE "blocklist" DROP CONSTRAINT "FK_62b7ade94540f9f8d8bede54b99";
DROP INDEX "public"."IDX_6bbafa28411e6046421991ea21";
CREATE SEQUENCE IF NOT EXISTS "blocklist_id_seq" OWNED BY "blocklist"."id";
ALTER TABLE "blocklist" ALTER COLUMN "id" SET DEFAULT nextval('"blocklist_id_seq"');
ALTER TABLE "blocklist" ALTER COLUMN "id" DROP DEFAULT;
CREATE INDEX "IDX_ae34e6b153a90672eb9dc4857d" ON "watchlist" ("requestedById");
CREATE INDEX "IDX_6641da8d831b93dfcb429f8b8b" ON "watchlist" ("mediaId");
CREATE INDEX "IDX_707b033c2d0653f75213614789" ON "issue_comment" ("userId");
CREATE INDEX "IDX_180710fead1c94ca499c57a7d4" ON "issue_comment" ("issueId");
CREATE INDEX "IDX_53d04c07c3f4f54eae372ed665" ON "issue" ("issueType");
CREATE INDEX "IDX_276e20d053f3cff1645803c95d" ON "issue" ("mediaId");
CREATE INDEX "IDX_10b17b49d1ee77e7184216001e" ON "issue" ("createdById");
CREATE INDEX "IDX_da88a1019c850d1a7b143ca02e" ON "issue" ("modifiedById");
CREATE INDEX "IDX_6f14737e346d6b27d8e50d2157" ON "season_request" ("requestId");
CREATE INDEX "IDX_a1aa713f41c99e9d10c48da75a" ON "media_request" ("mediaId");
CREATE INDEX "IDX_6997bee94720f1ecb7f3113709" ON "media_request" ("requestedById");
CREATE INDEX "IDX_f4fc4efa14c3ba2b29c4525fa1" ON "media_request" ("modifiedById");
CREATE INDEX "IDX_03f7958328e311761b0de675fb" ON "user_push_subscription" ("userId");
CREATE INDEX "IDX_09b94c932e84635c5461f3c0a9" ON "blocklist" ("tmdbId");
CREATE INDEX "IDX_356721a49f145aa439c16e6b99" ON "blocklist" ("userId");
CREATE INDEX "IDX_087099b39600be695591da9a49" ON "season" ("mediaId");
ALTER TABLE "blocklist" ADD CONSTRAINT "FK_356721a49f145aa439c16e6b999" FOREIGN KEY ("userId") REFERENCES "user"("id") ON DELETE NO ACTION ON UPDATE NO ACTION;
ALTER TABLE "blocklist" ADD CONSTRAINT "FK_5c8af2d0e83b3be6d250eccc19d" FOREIGN KEY ("mediaId") REFERENCES "media"("id") ON DELETE CASCADE ON UPDATE NO ACTION;
-- @migration RecoveryLinkExpirationDateTime1771337333450
ALTER TABLE "user" ALTER COLUMN "recoveryLinkExpirationDate" TYPE TIMESTAMP WITH TIME ZONE;
-- @migration FixBlocklistIdDefault1772000000000
ALTER TABLE "blocklist" ALTER COLUMN "id" SET DEFAULT nextval('public."blocklist_id_seq"'::regclass);
SELECT setval('public."blocklist_id_seq"', COALESCE((SELECT MAX("id") FROM "blocklist"), 0) + 1, false);
-- @migration AddMediaTypeToUniqueConstraints1772048000333
ALTER TABLE "watchlist" DROP CONSTRAINT "UNIQUE_USER_DB";
ALTER TABLE "watchlist" ADD CONSTRAINT "UNIQUE_USER_DB" UNIQUE ("tmdbId", "mediaType", "requestedById");
CREATE SEQUENCE IF NOT EXISTS "blocklist_id_seq" OWNED BY "blocklist"."id";
ALTER TABLE "blocklist" ALTER COLUMN "id" SET DEFAULT nextval('"blocklist_id_seq"');
ALTER TABLE "blocklist" DROP CONSTRAINT "UQ_6bbafa28411e6046421991ea21c";
ALTER TABLE "blocklist" ADD CONSTRAINT "UQ_81504e02db89b4c1e3152729fa6" UNIQUE ("tmdbId", "mediaType");
-- @migration UpgradeConnectTypeORM1777045867383
ALTER TABLE "session" ADD "destroyedAt" TIMESTAMP;
-- @migration AddDiscordIdsColumn1779783365432
ALTER TABLE "user_settings" ADD "discordIds" text;
UPDATE "user_settings" SET "discordIds" = '["' || "discordId" || '"]' WHERE "discordId" IS NOT NULL AND "discordId" != '';
ALTER TABLE "user_settings" DROP COLUMN "discordId";
-- @migration AddIgnoreQuotaToMediaRequest1781732098511
ALTER TABLE "media_request" ADD "ignoreQuota" boolean NOT NULL DEFAULT false;
-- @migration RemapOverseerrDeletedStatus1789257612345
UPDATE "season" SET "status" = 7 WHERE "status" = 6;
UPDATE "season" SET "status4k" = 7 WHERE "status4k" = 6;
UPDATE "media" SET "status" = 7 WHERE "status" = 6 AND NOT EXISTS (SELECT 1 FROM "blocklist" WHERE "blocklist"."tmdbId" = "media"."tmdbId" AND "blocklist"."mediaType" = "media"."mediaType");
UPDATE "media" SET "status4k" = 7 WHERE "status4k" = 6 AND NOT EXISTS (SELECT 1 FROM "blocklist" WHERE "blocklist"."tmdbId" = "media"."tmdbId" AND "blocklist"."mediaType" = "media"."mediaType");
-- @migration AddMediaPlexRatingKeys1794666034616
ALTER TABLE "media" ADD "plexRatingKeys" text;
-- @migration DeleteFarFutureSessions1797443991789
DELETE FROM "session" WHERE "expiredAt" > {NOW_PLUS_31_DAYS_MS};
-- @migration AddBooks1797537600000
CREATE TABLE "book" ("id" SERIAL NOT NULL, "asin" character varying NOT NULL, "title" character varying NOT NULL, "subtitle" character varying, "authors" text NOT NULL, "narrators" text NOT NULL, "series" text NOT NULL, "description" text, "imageUrl" character varying, "releaseDate" character varying, "runtimeMinutes" integer, "language" character varying, "status" integer NOT NULL DEFAULT '1', "listenarrId" integer, "audiobookshelfId" character varying, "createdAt" TIMESTAMP WITH TIME ZONE NOT NULL DEFAULT now(), "updatedAt" TIMESTAMP WITH TIME ZONE NOT NULL DEFAULT now(), CONSTRAINT "UQ_7163e5f78e48862a0e9d251cf00" UNIQUE ("asin"), CONSTRAINT "PK_a3afef72ec8f80e6e5c310b28a4" PRIMARY KEY ("id"));
CREATE INDEX "IDX_fac9b3d50c3e1f1f96d2a4657f" ON "book" ("status");
CREATE TABLE "book_request" ("id" SERIAL NOT NULL, "status" integer NOT NULL, "anotherRecording" boolean NOT NULL DEFAULT false, "failureReason" text, "createdAt" TIMESTAMP WITH TIME ZONE NOT NULL DEFAULT now(), "updatedAt" TIMESTAMP WITH TIME ZONE NOT NULL DEFAULT now(), "bookId" integer NOT NULL, "requestedById" integer NOT NULL, "modifiedById" integer, CONSTRAINT "PK_b858047bddd5d757cd3bd2c4dcd" PRIMARY KEY ("id"));
CREATE INDEX "IDX_7a21537b65168ec3714115e1e5" ON "book_request" ("status");
CREATE INDEX "IDX_b5e76bf7c1a32e525fc09905da" ON "book_request" ("bookId");
CREATE INDEX "IDX_ed863d2b3d2dddec972b2f97a2" ON "book_request" ("requestedById");
ALTER TABLE "book_request" ADD CONSTRAINT "FK_b5e76bf7c1a32e525fc09905da3" FOREIGN KEY ("bookId") REFERENCES "book"("id") ON DELETE CASCADE ON UPDATE NO ACTION;
ALTER TABLE "book_request" ADD CONSTRAINT "FK_ed863d2b3d2dddec972b2f97a2c" FOREIGN KEY ("requestedById") REFERENCES "user"("id") ON DELETE CASCADE ON UPDATE NO ACTION;
ALTER TABLE "book_request" ADD CONSTRAINT "FK_18d3484c3e9acb85af0a8945432" FOREIGN KEY ("modifiedById") REFERENCES "user"("id") ON DELETE SET NULL ON UPDATE NO ACTION;
