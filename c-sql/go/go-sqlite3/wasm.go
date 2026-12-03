// Copyright 2026 The collaboCore authors. Licensed under the MIT license, as
// github.com/mattn/go-sqlite3, whose API this package keeps.

//go:build wasip1

package sqlite3

import "unsafe"

// The SQLite C library, linked beside the program by the c-sql add-on's
// runtime (runtime/sqlite.c). Handles are the C pointers. Strings and byte
// slices go as a pointer and a length into the program's memory.

//go:wasmimport sqlite3 open
//go:noescape
func c_open(name unsafe.Pointer, n int32, flags int32, db *uint32) int32

//go:wasmimport sqlite3 close
func c_close(db uint32) int32

//go:wasmimport sqlite3 errmsg
//go:noescape
func c_errmsg(db uint32, buf unsafe.Pointer, n int32) int32

//go:wasmimport sqlite3 errstr
//go:noescape
func c_errstr(rc int32, buf unsafe.Pointer, n int32) int32

//go:wasmimport sqlite3 extended_errcode
func c_extended_errcode(db uint32) int32

//go:wasmimport sqlite3 busy_timeout
func c_busy_timeout(db uint32, ms int32) int32

//go:wasmimport sqlite3 prepare
//go:noescape
func c_prepare(db uint32, sql unsafe.Pointer, n int32, stmt *uint32, tail *int32) int32

//go:wasmimport sqlite3 finalize
func c_finalize(stmt uint32) int32

//go:wasmimport sqlite3 reset
func c_reset(stmt uint32) int32

//go:wasmimport sqlite3 clear_bindings
func c_clear_bindings(stmt uint32) int32

//go:wasmimport sqlite3 bind_parameter_count
func c_bind_parameter_count(stmt uint32) int32

//go:wasmimport sqlite3 bind_parameter_index
//go:noescape
func c_bind_parameter_index(stmt uint32, name unsafe.Pointer, n int32) int32

//go:wasmimport sqlite3 bind_null
func c_bind_null(stmt uint32, i int32) int32

//go:wasmimport sqlite3 bind_int64
func c_bind_int64(stmt uint32, i int32, v int64) int32

//go:wasmimport sqlite3 bind_double
func c_bind_double(stmt uint32, i int32, v float64) int32

//go:wasmimport sqlite3 bind_text
//go:noescape
func c_bind_text(stmt uint32, i int32, p unsafe.Pointer, n int32) int32

//go:wasmimport sqlite3 bind_blob
//go:noescape
func c_bind_blob(stmt uint32, i int32, p unsafe.Pointer, n int32) int32

//go:wasmimport sqlite3 step
func c_step(stmt uint32) int32

//go:wasmimport sqlite3 column_count
func c_column_count(stmt uint32) int32

//go:wasmimport sqlite3 column_name
//go:noescape
func c_column_name(stmt uint32, i int32, buf unsafe.Pointer, n int32) int32

//go:wasmimport sqlite3 column_decltype
//go:noescape
func c_column_decltype(stmt uint32, i int32, buf unsafe.Pointer, n int32) int32

//go:wasmimport sqlite3 column_type
func c_column_type(stmt uint32, i int32) int32

//go:wasmimport sqlite3 column_int64
func c_column_int64(stmt uint32, i int32) int64

//go:wasmimport sqlite3 column_double
func c_column_double(stmt uint32, i int32) float64

//go:wasmimport sqlite3 column_bytes
func c_column_bytes(stmt uint32, i int32) int32

//go:wasmimport sqlite3 column_copy
//go:noescape
func c_column_copy(stmt uint32, i int32, buf unsafe.Pointer, n int32) int32

//go:wasmimport sqlite3 changes64
func c_changes64(db uint32) int64

//go:wasmimport sqlite3 last_insert_rowid
func c_last_insert_rowid(db uint32) int64

//go:wasmimport sqlite3 get_autocommit
func c_get_autocommit(db uint32) int32

//go:wasmimport sqlite3 libversion
//go:noescape
func c_libversion(buf unsafe.Pointer, n int32) int32

//go:wasmimport sqlite3 set_deadline
func c_set_deadline(db uint32, unixNano int64)

//go:wasmimport sqlite3 stmt_busy
func c_stmt_busy(stmt uint32) int32
