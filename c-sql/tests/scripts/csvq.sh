#!/bin/sh
# csvq (SQL over CSV files) through c-sql; see sqlite.sh.
q() { printf '$ c-sql %s\n' "$*"; $CSQL "$@"; echo "[exit $?]"; }
printf 'id,name,dept,salary\n1,alice,eng,120\n2,bob,ops,90\n3,carol,eng,130\n4,dan,sales,70\n' > staff.csv
printf 'dept\tfloor\neng\t3\nops\t1\nsales\t2\n' > depts.tsv
q open files csvq:.
q run files "select dept, count(*) as n, sum(salary) as total from staff group by dept order by dept"
q run files --csv "select s.name, d.floor from staff s join \`depts.tsv\` d on s.dept = d.dept order by s.id"
q run files --json "select name from staff where salary > 100 order by name"
q run files "select * from missing"
q close files
