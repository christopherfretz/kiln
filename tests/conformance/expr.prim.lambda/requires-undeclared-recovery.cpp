// [temp.pre]/9, WP-3974: a malformed lambda constraint already has its own diagnostic.
//@ expect: compile-fail
//@ std: c++23
//@ strict-diags
//@ diag: 10:31 error "use of undeclared identifier 'Missing'"
//@ diag: 11:36 error "use of undeclared identifier 'Missing'"
//@ diag: 12:34 error "use of undeclared identifier 'Missing'"
//@ diag: 13:38 error "use of undeclared identifier 'Missing'"
//@ diag: 14:39 error "use of undeclared identifier 'Missing'"
void e() { [](auto) requires (Missing) {}(1); }
void f() { []<class T>() requires (Missing) {}.template operator()<int>(); }
void g() { []<class T> requires (Missing) () {}.template operator()<int>(); }
void h() { [](auto) requires (sizeof(Missing) > 0) {}(1); }
void k() { [](auto) requires (true && Missing) {}(1); }
