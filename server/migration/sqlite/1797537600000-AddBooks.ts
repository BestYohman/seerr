import type { MigrationInterface, QueryRunner } from 'typeorm';

export class AddBooks1797537600000 implements MigrationInterface {
  name = 'AddBooks1797537600000';

  public async up(queryRunner: QueryRunner): Promise<void> {
    await queryRunner.query(
      `CREATE TABLE "book" ("id" integer PRIMARY KEY AUTOINCREMENT NOT NULL, "asin" varchar NOT NULL, "title" varchar NOT NULL, "subtitle" varchar, "authors" text NOT NULL, "narrators" text NOT NULL, "series" text NOT NULL, "description" text, "imageUrl" varchar, "releaseDate" varchar, "runtimeMinutes" integer, "language" varchar, "status" integer NOT NULL DEFAULT (1), "listenarrId" integer, "audiobookshelfId" varchar, "createdAt" datetime NOT NULL DEFAULT (CURRENT_TIMESTAMP), "updatedAt" datetime NOT NULL DEFAULT (CURRENT_TIMESTAMP), CONSTRAINT "UQ_7163e5f78e48862a0e9d251cf00" UNIQUE ("asin"))`
    );
    await queryRunner.query(
      `CREATE INDEX "IDX_fac9b3d50c3e1f1f96d2a4657f" ON "book" ("status") `
    );
    await queryRunner.query(
      `CREATE TABLE "book_request" ("id" integer PRIMARY KEY AUTOINCREMENT NOT NULL, "status" integer NOT NULL, "anotherRecording" boolean NOT NULL DEFAULT (0), "failureReason" text, "createdAt" datetime NOT NULL DEFAULT (CURRENT_TIMESTAMP), "updatedAt" datetime NOT NULL DEFAULT (CURRENT_TIMESTAMP), "bookId" integer NOT NULL, "requestedById" integer NOT NULL, "modifiedById" integer, CONSTRAINT "FK_b5e76bf7c1a32e525fc09905da3" FOREIGN KEY ("bookId") REFERENCES "book" ("id") ON DELETE CASCADE ON UPDATE NO ACTION, CONSTRAINT "FK_ed863d2b3d2dddec972b2f97a2c" FOREIGN KEY ("requestedById") REFERENCES "user" ("id") ON DELETE CASCADE ON UPDATE NO ACTION, CONSTRAINT "FK_18d3484c3e9acb85af0a8945432" FOREIGN KEY ("modifiedById") REFERENCES "user" ("id") ON DELETE SET NULL ON UPDATE NO ACTION)`
    );
    await queryRunner.query(
      `CREATE INDEX "IDX_7a21537b65168ec3714115e1e5" ON "book_request" ("status") `
    );
    await queryRunner.query(
      `CREATE INDEX "IDX_b5e76bf7c1a32e525fc09905da" ON "book_request" ("bookId") `
    );
    await queryRunner.query(
      `CREATE INDEX "IDX_ed863d2b3d2dddec972b2f97a2" ON "book_request" ("requestedById") `
    );
  }

  public async down(queryRunner: QueryRunner): Promise<void> {
    await queryRunner.query(`DROP TABLE "book_request"`);
    await queryRunner.query(`DROP TABLE "book"`);
  }
}
