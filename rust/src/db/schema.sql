-- The database of Seerr, exactly as its last migration leaves it, so either version can open it.
CREATE TABLE "migrations" ("id" integer PRIMARY KEY AUTOINCREMENT NOT NULL, "timestamp" bigint NOT NULL, "name" varchar NOT NULL);
CREATE TABLE "issue_comment" ("id" integer PRIMARY KEY AUTOINCREMENT NOT NULL, "message" text NOT NULL, "createdAt" datetime NOT NULL DEFAULT (CURRENT_TIMESTAMP), "updatedAt" datetime NOT NULL DEFAULT (CURRENT_TIMESTAMP), "userId" integer, "issueId" integer, CONSTRAINT "FK_180710fead1c94ca499c57a7d42" FOREIGN KEY ("issueId") REFERENCES "issue" ("id") ON DELETE CASCADE ON UPDATE NO ACTION, CONSTRAINT "FK_707b033c2d0653f75213614789d" FOREIGN KEY ("userId") REFERENCES "user" ("id") ON DELETE CASCADE ON UPDATE NO ACTION);
CREATE TABLE "issue" ("id" integer PRIMARY KEY AUTOINCREMENT NOT NULL, "issueType" integer NOT NULL, "status" integer NOT NULL DEFAULT (1), "problemSeason" integer NOT NULL DEFAULT (0), "problemEpisode" integer NOT NULL DEFAULT (0), "createdAt" datetime NOT NULL DEFAULT (CURRENT_TIMESTAMP), "updatedAt" datetime NOT NULL DEFAULT (CURRENT_TIMESTAMP), "mediaId" integer, "createdById" integer, "modifiedById" integer, CONSTRAINT "FK_da88a1019c850d1a7b143ca02e5" FOREIGN KEY ("modifiedById") REFERENCES "user" ("id") ON DELETE CASCADE ON UPDATE NO ACTION, CONSTRAINT "FK_10b17b49d1ee77e7184216001e0" FOREIGN KEY ("createdById") REFERENCES "user" ("id") ON DELETE CASCADE ON UPDATE NO ACTION, CONSTRAINT "FK_276e20d053f3cff1645803c95d8" FOREIGN KEY ("mediaId") REFERENCES "media" ("id") ON DELETE CASCADE ON UPDATE NO ACTION);
CREATE TABLE "override_rule" ("id" integer PRIMARY KEY AUTOINCREMENT NOT NULL, "radarrServiceId" integer, "sonarrServiceId" integer, "users" varchar, "genre" varchar, "language" varchar, "keywords" varchar, "profileId" integer, "rootFolder" varchar, "tags" varchar, "createdAt" datetime NOT NULL DEFAULT (CURRENT_TIMESTAMP), "updatedAt" datetime NOT NULL DEFAULT (CURRENT_TIMESTAMP));
CREATE TABLE "season_request" ("id" integer PRIMARY KEY AUTOINCREMENT NOT NULL, "seasonNumber" integer NOT NULL, "status" integer NOT NULL DEFAULT (1), "createdAt" datetime NOT NULL DEFAULT (CURRENT_TIMESTAMP), "updatedAt" datetime NOT NULL DEFAULT (CURRENT_TIMESTAMP), "requestId" integer, CONSTRAINT "FK_6f14737e346d6b27d8e50d2157a" FOREIGN KEY ("requestId") REFERENCES "media_request" ("id") ON DELETE CASCADE ON UPDATE NO ACTION);
CREATE TABLE "season" ("id" integer PRIMARY KEY AUTOINCREMENT NOT NULL, "seasonNumber" integer NOT NULL, "status" integer NOT NULL DEFAULT (1), "createdAt" datetime NOT NULL DEFAULT (CURRENT_TIMESTAMP), "updatedAt" datetime NOT NULL DEFAULT (CURRENT_TIMESTAMP), "mediaId" integer, "status4k" integer NOT NULL DEFAULT (1), CONSTRAINT "FK_087099b39600be695591da9a49c" FOREIGN KEY ("mediaId") REFERENCES "media" ("id") ON DELETE CASCADE ON UPDATE NO ACTION);
CREATE TABLE "discover_slider" ("id" integer PRIMARY KEY AUTOINCREMENT NOT NULL, "type" integer NOT NULL, "order" integer NOT NULL, "isBuiltIn" boolean NOT NULL DEFAULT (0), "enabled" boolean NOT NULL DEFAULT (1), "title" varchar, "data" varchar, "createdAt" datetime NOT NULL DEFAULT (CURRENT_TIMESTAMP), "updatedAt" datetime NOT NULL DEFAULT (CURRENT_TIMESTAMP));
CREATE INDEX "IDX_707b033c2d0653f75213614789" ON "issue_comment" ("userId") ;
CREATE INDEX "IDX_180710fead1c94ca499c57a7d4" ON "issue_comment" ("issueId") ;
CREATE INDEX "IDX_53d04c07c3f4f54eae372ed665" ON "issue" ("issueType") ;
CREATE INDEX "IDX_276e20d053f3cff1645803c95d" ON "issue" ("mediaId") ;
CREATE INDEX "IDX_10b17b49d1ee77e7184216001e" ON "issue" ("createdById") ;
CREATE INDEX "IDX_da88a1019c850d1a7b143ca02e" ON "issue" ("modifiedById") ;
CREATE INDEX "IDX_6f14737e346d6b27d8e50d2157" ON "season_request" ("requestId") ;
CREATE INDEX "IDX_087099b39600be695591da9a49" ON "season" ("mediaId") ;
CREATE TABLE "user" ("id" integer PRIMARY KEY AUTOINCREMENT NOT NULL, "email" varchar NOT NULL, "username" varchar, "plexId" integer, "plexToken" varchar, "permissions" integer NOT NULL DEFAULT (0), "avatar" varchar NOT NULL, "createdAt" datetime NOT NULL DEFAULT (CURRENT_TIMESTAMP), "updatedAt" datetime NOT NULL DEFAULT (CURRENT_TIMESTAMP), "password" varchar, "userType" integer NOT NULL DEFAULT (1), "plexUsername" varchar, "resetPasswordGuid" varchar, "recoveryLinkExpirationDate" datetime, "movieQuotaLimit" integer, "movieQuotaDays" integer, "tvQuotaLimit" integer, "tvQuotaDays" integer, "jellyfinUsername" varchar, "jellyfinAuthToken" varchar, "jellyfinUserId" varchar, "jellyfinDeviceId" varchar, "avatarETag" varchar, "avatarVersion" varchar, CONSTRAINT "UQ_e12875dfb3b1d92d7d7c5377e22" UNIQUE ("email"));
CREATE TABLE "blocklist" ("id" integer PRIMARY KEY AUTOINCREMENT NOT NULL, "mediaType" varchar NOT NULL, "title" varchar, "tmdbId" integer NOT NULL, "blocklistedTags" varchar, "createdAt" datetime NOT NULL DEFAULT (CURRENT_TIMESTAMP), "userId" integer, "mediaId" integer, CONSTRAINT "REL_62b7ade94540f9f8d8bede54b9" UNIQUE ("mediaId"), CONSTRAINT "UQ_81504e02db89b4c1e3152729fa6" UNIQUE ("tmdbId", "mediaType"), CONSTRAINT "FK_5c8af2d0e83b3be6d250eccc19d" FOREIGN KEY ("mediaId") REFERENCES "media" ("id") ON DELETE CASCADE ON UPDATE NO ACTION, CONSTRAINT "FK_356721a49f145aa439c16e6b999" FOREIGN KEY ("userId") REFERENCES "user" ("id") ON DELETE NO ACTION ON UPDATE NO ACTION);
CREATE INDEX "IDX_356721a49f145aa439c16e6b99" ON "blocklist" ("userId") ;
CREATE INDEX "IDX_09b94c932e84635c5461f3c0a9" ON "blocklist" ("tmdbId") ;
CREATE TABLE "watchlist" ("id" integer PRIMARY KEY AUTOINCREMENT NOT NULL, "ratingKey" varchar NOT NULL, "mediaType" varchar NOT NULL, "title" varchar NOT NULL, "tmdbId" integer NOT NULL, "createdAt" datetime NOT NULL DEFAULT (CURRENT_TIMESTAMP), "updatedAt" datetime NOT NULL DEFAULT (CURRENT_TIMESTAMP), "requestedById" integer, "mediaId" integer, CONSTRAINT "UNIQUE_USER_DB" UNIQUE ("tmdbId", "mediaType", "requestedById"), CONSTRAINT "FK_6641da8d831b93dfcb429f8b8bc" FOREIGN KEY ("mediaId") REFERENCES "media" ("id") ON DELETE CASCADE ON UPDATE NO ACTION, CONSTRAINT "FK_ae34e6b153a90672eb9dc4857d7" FOREIGN KEY ("requestedById") REFERENCES "user" ("id") ON DELETE CASCADE ON UPDATE NO ACTION);
CREATE INDEX "IDX_939f205946256cc0d2a1ac51a8" ON "watchlist" ("tmdbId");
CREATE INDEX "IDX_ae34e6b153a90672eb9dc4857d" ON "watchlist" ("requestedById");
CREATE INDEX "IDX_6641da8d831b93dfcb429f8b8b" ON "watchlist" ("mediaId");
CREATE TABLE "session" ("expiredAt" bigint NOT NULL, "id" varchar(255) PRIMARY KEY NOT NULL, "json" text NOT NULL, "destroyedAt" datetime);
CREATE INDEX "IDX_28c5d1d16da7908c97c9bc2f74" ON "session" ("expiredAt") ;
CREATE TABLE "user_settings" ("id" integer PRIMARY KEY AUTOINCREMENT NOT NULL, "locale" varchar NOT NULL DEFAULT (''), "discoverRegion" varchar, "streamingRegion" varchar, "originalLanguage" varchar, "pgpKey" varchar, "discordIds" text, "pushbulletAccessToken" varchar, "pushoverApplicationToken" varchar, "pushoverUserKey" varchar, "pushoverSound" varchar, "telegramChatId" varchar, "telegramSendSilently" boolean, "watchlistSyncMovies" boolean, "watchlistSyncTv" boolean, "notificationTypes" text, "userId" integer, "telegramMessageThreadId" varchar, CONSTRAINT "REL_986a2b6d3c05eb4091bb8066f7" UNIQUE ("userId"), CONSTRAINT "FK_986a2b6d3c05eb4091bb8066f78" FOREIGN KEY ("userId") REFERENCES "user" ("id") ON DELETE CASCADE ON UPDATE NO ACTION);
CREATE TABLE "media_request" ("id" integer PRIMARY KEY AUTOINCREMENT NOT NULL, "status" integer NOT NULL, "createdAt" datetime NOT NULL DEFAULT (CURRENT_TIMESTAMP), "updatedAt" datetime NOT NULL DEFAULT (CURRENT_TIMESTAMP), "type" varchar NOT NULL, "mediaId" integer, "requestedById" integer, "modifiedById" integer, "is4k" boolean NOT NULL DEFAULT (0), "serverId" integer, "profileId" integer, "rootFolder" varchar, "languageProfileId" integer, "tags" text, "isAutoRequest" boolean NOT NULL DEFAULT (0), "ignoreQuota" boolean NOT NULL DEFAULT (0), CONSTRAINT "FK_a1aa713f41c99e9d10c48da75a0" FOREIGN KEY ("mediaId") REFERENCES "media" ("id") ON DELETE CASCADE ON UPDATE NO ACTION, CONSTRAINT "FK_6997bee94720f1ecb7f31137095" FOREIGN KEY ("requestedById") REFERENCES "user" ("id") ON DELETE CASCADE ON UPDATE NO ACTION, CONSTRAINT "FK_f4fc4efa14c3ba2b29c4525fa15" FOREIGN KEY ("modifiedById") REFERENCES "user" ("id") ON DELETE SET NULL ON UPDATE NO ACTION);
CREATE INDEX "IDX_f4fc4efa14c3ba2b29c4525fa1" ON "media_request" ("modifiedById") ;
CREATE INDEX "IDX_6997bee94720f1ecb7f3113709" ON "media_request" ("requestedById") ;
CREATE INDEX "IDX_a1aa713f41c99e9d10c48da75a" ON "media_request" ("mediaId") ;
CREATE INDEX "IDX_4c696e8ed36ae34fe18abe59d2" ON "media_request" ("status") ;
CREATE TABLE "user_push_subscription" ("id" integer PRIMARY KEY AUTOINCREMENT NOT NULL, "endpoint" varchar NOT NULL, "p256dh" varchar NOT NULL, "auth" varchar NOT NULL, "userId" integer, "userAgent" varchar, "createdAt" datetime DEFAULT (CURRENT_TIMESTAMP), CONSTRAINT "UQ_6427d07d9a171a3a1ab87480005" UNIQUE ("endpoint", "userId"), CONSTRAINT "FK_03f7958328e311761b0de675fbe" FOREIGN KEY ("userId") REFERENCES "user" ("id") ON DELETE CASCADE ON UPDATE NO ACTION);
CREATE INDEX "IDX_03f7958328e311761b0de675fb" ON "user_push_subscription" ("userId") ;
CREATE TABLE "media" ("id" integer PRIMARY KEY AUTOINCREMENT NOT NULL, "mediaType" varchar NOT NULL, "tmdbId" integer NOT NULL, "tvdbId" integer, "imdbId" varchar, "status" integer NOT NULL DEFAULT (1), "status4k" integer NOT NULL DEFAULT (1), "createdAt" datetime NOT NULL DEFAULT (CURRENT_TIMESTAMP), "updatedAt" datetime NOT NULL DEFAULT (CURRENT_TIMESTAMP), "lastSeasonChange" datetime NOT NULL DEFAULT (CURRENT_TIMESTAMP), "mediaAddedAt" datetime DEFAULT (CURRENT_TIMESTAMP), "serviceId" integer, "serviceId4k" integer, "externalServiceId" integer, "externalServiceId4k" integer, "externalServiceSlug" varchar, "externalServiceSlug4k" varchar, "ratingKey" varchar, "ratingKey4k" varchar, "jellyfinMediaId" varchar, "jellyfinMediaId4k" varchar, "plexRatingKeys" text, CONSTRAINT "UQ_41a289eb1fa489c1bc6f38d9c3c" UNIQUE ("tvdbId"));
CREATE INDEX "IDX_f8233358694d1677a67899b90a" ON "media" ("tmdbId", "mediaType") ;
CREATE INDEX "IDX_5d6218de4f547909391a5c1347" ON "media" ("status4k") ;
CREATE INDEX "IDX_c730c2d67f271a372c39a07b7e" ON "media" ("status") ;
CREATE INDEX "IDX_7ff2d11f6a83cb52386eaebe74" ON "media" ("imdbId") ;
CREATE INDEX "IDX_41a289eb1fa489c1bc6f38d9c3" ON "media" ("tvdbId") ;
CREATE INDEX "IDX_7157aad07c73f6a6ae3bbd5ef5" ON "media" ("tmdbId") ;
CREATE TABLE "book" ("id" integer PRIMARY KEY AUTOINCREMENT NOT NULL, "asin" varchar NOT NULL, "title" varchar NOT NULL, "subtitle" varchar, "authors" text NOT NULL, "narrators" text NOT NULL, "series" text NOT NULL, "description" text, "imageUrl" varchar, "releaseDate" varchar, "runtimeMinutes" integer, "language" varchar, "status" integer NOT NULL DEFAULT (1), "listenarrId" integer, "audiobookshelfId" varchar, "createdAt" datetime NOT NULL DEFAULT (CURRENT_TIMESTAMP), "updatedAt" datetime NOT NULL DEFAULT (CURRENT_TIMESTAMP), CONSTRAINT "UQ_7163e5f78e48862a0e9d251cf00" UNIQUE ("asin"));
CREATE INDEX "IDX_fac9b3d50c3e1f1f96d2a4657f" ON "book" ("status") ;
CREATE TABLE "book_request" ("id" integer PRIMARY KEY AUTOINCREMENT NOT NULL, "status" integer NOT NULL, "anotherRecording" boolean NOT NULL DEFAULT (0), "failureReason" text, "createdAt" datetime NOT NULL DEFAULT (CURRENT_TIMESTAMP), "updatedAt" datetime NOT NULL DEFAULT (CURRENT_TIMESTAMP), "bookId" integer NOT NULL, "requestedById" integer NOT NULL, "modifiedById" integer, CONSTRAINT "FK_b5e76bf7c1a32e525fc09905da3" FOREIGN KEY ("bookId") REFERENCES "book" ("id") ON DELETE CASCADE ON UPDATE NO ACTION, CONSTRAINT "FK_ed863d2b3d2dddec972b2f97a2c" FOREIGN KEY ("requestedById") REFERENCES "user" ("id") ON DELETE CASCADE ON UPDATE NO ACTION, CONSTRAINT "FK_18d3484c3e9acb85af0a8945432" FOREIGN KEY ("modifiedById") REFERENCES "user" ("id") ON DELETE SET NULL ON UPDATE NO ACTION);
CREATE INDEX "IDX_7a21537b65168ec3714115e1e5" ON "book_request" ("status") ;
CREATE INDEX "IDX_b5e76bf7c1a32e525fc09905da" ON "book_request" ("bookId") ;
CREATE INDEX "IDX_ed863d2b3d2dddec972b2f97a2" ON "book_request" ("requestedById") ;
INSERT INTO "migrations" ("id", "timestamp", "name") VALUES
(1, 1603944374840, 'InitialMigration1603944374840'),
(2, 1605085519544, 'SeasonStatus1605085519544'),
(3, 1606730060700, 'CascadeMigration1606730060700'),
(4, 1607928251245, 'DropImdbIdConstraint1607928251245'),
(5, 1608219049304, 'AddUserRequestDeleteCascades1608219049304'),
(6, 1608477467935, 'AddLastSeasonChangeMedia1608477467935'),
(7, 1608477467936, 'ForceDropImdbUniqueConstraint1608477467936'),
(8, 1609236552057, 'RemoveTmdbIdUniqueConstraint1609236552057'),
(9, 1610070934506, 'LocalUsers1610070934506'),
(10, 1610370640747, 'Add4kStatusFields1610370640747'),
(11, 1610522845513, 'AddMediaAddedFieldToMedia1610522845513'),
(12, 1611508672722, 'AddDisplayNameToUser1611508672722'),
(13, 1611757511674, 'SonarrRadarrSyncServiceFields1611757511674'),
(14, 1611801511397, 'AddRatingKeysToMedia1611801511397'),
(15, 1612482778137, 'AddResetPasswordGuidAndExpiryDate1612482778137'),
(16, 1612571545781, 'AddLanguageProfileId1612571545781'),
(17, 1613379909641, 'AddJellyfinUserParams1613379909641'),
(18, 1613412948344, 'ServerTypeEnum1613412948344'),
(19, 1613615266968, 'CreateUserSettings1613615266968'),
(20, 1613670041760, 'AddJellyfinDeviceId1613670041760'),
(21, 1613955393450, 'UpdateUserSettingsRegions1613955393450'),
(22, 1614334195680, 'AddTelegramSettingsToUserSettings1614334195680'),
(23, 1615333940450, 'AddPGPToUserSettings1615333940450'),
(24, 1616576677254, 'AddUserQuotaFields1616576677254'),
(25, 1617624225464, 'CreateTagsFieldonMediaRequest1617624225464'),
(26, 1617730837489, 'AddUserSettingsNotificationAgentsField1617730837489'),
(27, 1618912653565, 'CreateUserPushSubscriptions1618912653565'),
(28, 1619239659754, 'AddUserSettingsLocale1619239659754'),
(29, 1619339817343, 'AddUserSettingsNotificationTypes1619339817343'),
(30, 1634904083966, 'AddIssues1634904083966'),
(31, 1635079863457, 'AddPushbulletPushoverUserSettings1635079863457'),
(32, 1660632269368, 'AddWatchlistSyncUserSetting1660632269368'),
(33, 1660714479373, 'AddMediaRequestIsAutoRequestedField1660714479373'),
(34, 1672041273674, 'AddDiscoverSlider1672041273674'),
(35, 1682608634546, 'AddWatchlists1682608634546'),
(36, 1697393491630, 'AddUserPushoverSound1697393491630'),
(37, 1699901142442, 'AddBlacklist1699901142442'),
(38, 1727907530757, 'AddUserSettingsStreamingRegion1727907530757'),
(39, 1734287582736, 'AddTelegramMessageThreadId1734287582736'),
(40, 1734805733535, 'AddOverrideRules1734805733535'),
(41, 1737320080282, 'AddBlacklistTagsColumn1737320080282'),
(42, 1743023610704, 'UpdateWebPush1743023610704'),
(43, 1743107645301, 'AddUserAvatarCacheFields1743107645301'),
(44, 1745492372230, 'UpdateWebPush1745492372230'),
(45, 1765233385034, 'AddUniqueConstraintToPushSubscription1765233385034'),
(46, 1770627968781, 'AddPerformanceIndexes1770627968781'),
(47, 1771080196816, 'RenameBlacklistToBlocklist1771080196816'),
(48, 1771259394105, 'AddForeignKeyIndexes1771259394105'),
(49, 1771337037917, 'RecoveryLinkExpirationDateTime1771337037917'),
(50, 1772047972752, 'AddMediaTypeToUniqueConstraints1772047972752'),
(51, 1777045861167, 'UpgradeConnectTypeORM1777045861167'),
(52, 1779783365432, 'AddDiscordIdsColumn1779783365432'),
(53, 1781732036510, 'AddIgnoreQuotaToMediaRequest1781732036510'),
(54, 1786619443939, 'DropPushSubscriptionAuthUnique1786619443939'),
(55, 1789257612345, 'RemapOverseerrDeletedStatus1789257612345'),
(56, 1794666022028, 'AddMediaPlexRatingKeys1794666022028'),
(57, 1797443991789, 'DeleteFarFutureSessions1797443991789'),
(58, 1797537600000, 'AddBooks1797537600000');
