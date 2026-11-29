//! What the database needs for commits: one function that applies a whole unit of work in one
//! transaction. PostgREST runs each call to a function in a transaction of its own, so a failure
//! anywhere leaves nothing behind.
//!
//! It runs as whoever called it (`SECURITY INVOKER`): the grants and row level security that
//! hold for the tables over REST hold here too. Names go through `format('%I')`, and values
//! through `jsonb_populate_record`, which reads each one as its column's type.

/// Installs `ravenrs_commit(changes jsonb)` in the schema PostgREST serves. Run it once, as
/// whoever owns that schema, and then grant `EXECUTE` to the roles that write:
///
/// ```sql
/// SET search_path TO api;  -- the schema PostgREST serves
/// -- SERVER_SQL here
/// REVOKE EXECUTE ON FUNCTION ravenrs_commit(jsonb) FROM PUBLIC;
/// GRANT EXECUTE ON FUNCTION ravenrs_commit(jsonb) TO authenticated;
/// NOTIFY pgrst, 'reload schema';
/// ```
pub const SERVER_SQL: &str = r#"
CREATE OR REPLACE FUNCTION ravenrs_commit(changes jsonb) RETURNS jsonb
LANGUAGE plpgsql SECURITY INVOKER AS $ravenrs$
DECLARE
  change jsonb;
  resource text;
  key_column text;
  key_value jsonb;
  columns text;
  which text;
  stored bigint;
  affected bigint;
BEGIN
  FOR change IN SELECT value FROM jsonb_array_elements(changes) LOOP
    resource := change->>'resource';
    key_column := change->>'key_column';
    key_value := jsonb_build_object(key_column, change->'key');
    SELECT string_agg(format('%I', name), ', ') INTO columns
      FROM jsonb_object_keys(CASE WHEN jsonb_typeof(change->'values') = 'object'
                                  THEN change->'values' ELSE '{}'::jsonb END) AS name;
    which := format('%I = (SELECT %I FROM jsonb_populate_record(NULL::%I, $1))',
                    key_column, key_column, resource);
    -- Only at the version it was read at: someone else's keeping in between leaves nothing to
    -- change, in the same statement.
    IF change->>'version_column' IS NOT NULL THEN
      which := which || format(' AND COALESCE(%I, 0) = ($2)::bigint', change->>'version_column');
    END IF;
    CASE change->>'op'
    WHEN 'insert' THEN
      EXECUTE format('INSERT INTO %I (%s) SELECT %s FROM jsonb_populate_record(NULL::%I, $1)',
                     resource, columns, columns, resource)
        USING change->'values';
    WHEN 'update' THEN
      IF columns IS NULL THEN
        EXECUTE format('SELECT 1 FROM %I WHERE %s', resource, which)
          USING key_value, change->>'version';
      ELSE
        EXECUTE format('UPDATE %I SET (%s) = (SELECT %s FROM jsonb_populate_record(NULL::%I, $3)) WHERE %s',
                       resource, columns, columns, resource, which)
          USING key_value, change->>'version', change->'values';
      END IF;
      GET DIAGNOSTICS affected = ROW_COUNT;
    WHEN 'delete' THEN
      EXECUTE format('DELETE FROM %I WHERE %s', resource, which)
        USING key_value, change->>'version';
      GET DIAGNOSTICS affected = ROW_COUNT;
    ELSE
      RAISE EXCEPTION 'unknown change %', change->>'op' USING ERRCODE = '22023';
    END CASE;
    IF affected = 0 AND change->>'version_column' IS NOT NULL THEN
      EXECUTE format('SELECT COALESCE(%I, 0) FROM %I WHERE %I = (SELECT %I FROM jsonb_populate_record(NULL::%I, $1))',
                     change->>'version_column', resource, key_column, key_column, resource)
        INTO stored USING key_value;
      IF stored IS NOT NULL THEN
        RAISE EXCEPTION 'someone else kept a record of % after it was read', resource
          USING ERRCODE = 'PT409', HINT = 'outdated',
                DETAIL = jsonb_build_object('entity', change->>'entity', 'key', change->>'key',
                                            'read', (change->>'version')::bigint, 'stored', stored)::text;
      END IF;
    END IF;
    -- A record gone already is not deleted twice; one to change is missing.
    IF affected = 0 AND change->>'op' = 'update' THEN
      RAISE EXCEPTION 'a record of % is gone, or is not yours to change', resource
        USING ERRCODE = 'PT409';
    END IF;
    affected := NULL;
  END LOOP;
  RETURN jsonb_build_object('applied', jsonb_array_length(changes));
END
$ravenrs$;
"#;
