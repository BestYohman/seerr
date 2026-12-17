import type { MigrationInterface, QueryRunner } from 'typeorm';

export class AddBooks1797537600000 implements MigrationInterface {
  name = 'AddBooks1797537600000';

  public async up(queryRunner: QueryRunner): Promise<void> {
    await queryRunner.query(
      `CREATE TABLE "book" ("id" SERIAL NOT NULL, "asin" character varying NOT NULL, "title" character varying NOT NULL, "subtitle" character varying, "authors" text NOT NULL, "narrators" text NOT NULL, "series" text NOT NULL, "description" text, "imageUrl" character varying, "releaseDate" character varying, "runtimeMinutes" integer, "language" character varying, "status" integer NOT NULL DEFAULT '1', "listenarrId" integer, "audiobookshelfId" character varying, "createdAt" TIMESTAMP WITH TIME ZONE NOT NULL DEFAULT now(), "updatedAt" TIMESTAMP WITH TIME ZONE NOT NULL DEFAULT now(), CONSTRAINT "UQ_7163e5f78e48862a0e9d251cf00" UNIQUE ("asin"), CONSTRAINT "PK_a3afef72ec8f80e6e5c310b28a4" PRIMARY KEY ("id"))`
    );
    await queryRunner.query(
      `CREATE INDEX "IDX_fac9b3d50c3e1f1f96d2a4657f" ON "book" ("status") `
    );
    await queryRunner.query(
      `CREATE TABLE "book_request" ("id" SERIAL NOT NULL, "status" integer NOT NULL, "anotherRecording" boolean NOT NULL DEFAULT false, "failureReason" text, "createdAt" TIMESTAMP WITH TIME ZONE NOT NULL DEFAULT now(), "updatedAt" TIMESTAMP WITH TIME ZONE NOT NULL DEFAULT now(), "bookId" integer NOT NULL, "requestedById" integer NOT NULL, "modifiedById" integer, CONSTRAINT "PK_b858047bddd5d757cd3bd2c4dcd" PRIMARY KEY ("id"))`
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
    await queryRunner.query(
      `ALTER TABLE "book_request" ADD CONSTRAINT "FK_b5e76bf7c1a32e525fc09905da3" FOREIGN KEY ("bookId") REFERENCES "book"("id") ON DELETE CASCADE ON UPDATE NO ACTION`
    );
    await queryRunner.query(
      `ALTER TABLE "book_request" ADD CONSTRAINT "FK_ed863d2b3d2dddec972b2f97a2c" FOREIGN KEY ("requestedById") REFERENCES "user"("id") ON DELETE CASCADE ON UPDATE NO ACTION`
    );
    await queryRunner.query(
      `ALTER TABLE "book_request" ADD CONSTRAINT "FK_18d3484c3e9acb85af0a8945432" FOREIGN KEY ("modifiedById") REFERENCES "user"("id") ON DELETE SET NULL ON UPDATE NO ACTION`
    );
  }

  public async down(queryRunner: QueryRunner): Promise<void> {
    await queryRunner.query(`DROP TABLE "book_request"`);
    await queryRunner.query(`DROP TABLE "book"`);
  }
}
