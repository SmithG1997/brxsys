-- Pipelines can't be switched off any more: a column that should do nothing has an empty one.
ALTER TABLE pipelines DROP COLUMN enabled;
