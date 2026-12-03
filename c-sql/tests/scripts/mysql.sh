#!/bin/sh
# MySQL/MariaDB through c-sql ($MY_DSN, password in $MY_PW); see sqlite.sh.
q() { printf '$ c-sql %s\n' "$*"; $CSQL "$@"; echo "[exit $?]"; }
echo "\$ c-sql open my \$MY_DSN --password-env MY_PW"
$CSQL open my "$MY_DSN" --password-env MY_PW | sed 's/(MariaDB .*/(MariaDB ...)/'; echo "[exit $?]"
q run my "drop table if exists csql_items; create table csql_items (id int auto_increment primary key, name varchar(40), price decimal(8,2), at datetime default '2024-05-01 12:00:00')"
q run my "insert into csql_items (name, price) values ('pen', 1.5), ('book', 12.25)"
q run my "select id, name, price, at from csql_items order by id"
q run my --json "select id, name, price from csql_items order by id"
q run my '\dt'
q run my "set @x = 5"
q run my "select @x as x"
q run my "select * from nosuch"
q run my "drop table csql_items"
q close my
