-- Raven Fusion SQL — sample statements.
-- The caret decides what runs: the selection, or the statement under it.

SELECT p.person_id,
       n.display_name,
       p.applicant_number
FROM   per_all_people_f p
JOIN   per_person_names_f n ON n.person_id = p.person_id
WHERE  p.effective_end_date > SYSDATE
ORDER  BY n.display_name;

-- A bind: the app asks for the value before running.
SELECT p.person_id, n.display_name, e.email_address
FROM   per_all_people_f p
JOIN   per_person_names_f n ON n.person_id = p.person_id
LEFT   JOIN per_email_addresses e ON e.person_id = p.person_id
WHERE  p.person_id = :person_id;

SELECT ledger_id, name, currency_code
FROM   gl_ledgers
ORDER  BY name;

SELECT organization_id, name, internal_external_flag
FROM   hr_organization_units
ORDER  BY name;
