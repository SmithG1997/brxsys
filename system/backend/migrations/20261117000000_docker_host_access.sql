-- The docker permission is now docker_host_access: rename it where it's stored, in installed
-- packages and their snapshots, both in the grants and in the manifest as shipped, which is
-- checked again when it's read.
UPDATE packages
SET permissions = (
        SELECT json_group_array(IIF(value = 'docker', 'docker_host_access', value))
        FROM json_each(packages.permissions)
    ),
    manifest = json_set(manifest, '$.permissions', json((
        SELECT json_group_array(IIF(value = 'docker', 'docker_host_access', value))
        FROM json_each(packages.manifest, '$.permissions')
    )))
WHERE EXISTS (SELECT 1 FROM json_each(packages.permissions) WHERE value = 'docker')
   OR EXISTS (SELECT 1 FROM json_each(packages.manifest, '$.permissions') WHERE value = 'docker');

UPDATE snapshots
SET permissions = (
        SELECT json_group_array(IIF(value = 'docker', 'docker_host_access', value))
        FROM json_each(snapshots.permissions)
    ),
    manifest = json_set(manifest, '$.permissions', json((
        SELECT json_group_array(IIF(value = 'docker', 'docker_host_access', value))
        FROM json_each(snapshots.manifest, '$.permissions')
    )))
WHERE EXISTS (SELECT 1 FROM json_each(snapshots.permissions) WHERE value = 'docker')
   OR EXISTS (SELECT 1 FROM json_each(snapshots.manifest, '$.permissions') WHERE value = 'docker');
