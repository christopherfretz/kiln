// Perf guard (WP-3948): C++20 `subobjects_have_constexpr_dtor` must be
// memoized per completed class definition so a deep multi-field class DAG
// stays linear instead of O(fields^depth).
//@ args: -std=c++20
//@ expect: compile-ok

struct A0 { int x; };
struct A1 { A0 a, b, c; };
struct A2 { A1 a, b, c; };
struct A3 { A2 a, b, c; };
struct A4 { A3 a, b, c; };
struct A5 { A4 a, b, c; };
struct A6 { A5 a, b, c; };
struct A7 { A6 a, b, c; };
struct A8 { A7 a, b, c; };
struct A9 { A8 a, b, c; };
struct A10 { A9 a, b, c; };
struct A11 { A10 a, b, c; };
struct A12 { A11 a, b, c; };
struct A13 { A12 a, b, c; };
struct A14 { A13 a, b, c; };
struct A15 { A14 a, b, c; };
struct A16 { A15 a, b, c; };
struct A17 { A16 a, b, c; };
struct A18 { A17 a, b, c; };
struct A19 { A18 a, b, c; };
struct A20 { A19 a, b, c; };
struct A21 { A20 a, b, c; };
struct A22 { A21 a, b, c; };
struct A23 { A22 a, b, c; };
struct A24 { A23 a, b, c; };

static_assert(__is_literal_type(A24));

struct V { int v; };
struct B0 : virtual V {};
struct B1 { B0 a, b, c; };
struct B2 { B1 a, b, c; };
struct B3 { B2 a, b, c; };
struct B4 { B3 a, b, c; };
struct B5 { B4 a, b, c; };
struct B6 { B5 a, b, c; };
struct B7 { B6 a, b, c; };
struct B8 { B7 a, b, c; };
struct B9 { B8 a, b, c; };
struct B10 { B9 a, b, c; };
struct B11 { B10 a, b, c; };
struct B12 { B11 a, b, c; };
struct B13 { B12 a, b, c; };
struct B14 { B13 a, b, c; };
struct B15 { B14 a, b, c; };
struct B16 { B15 a, b, c; };
struct B17 { B16 a, b, c; };
struct B18 { B17 a, b, c; };
struct B19 { B18 a, b, c; };
struct B20 { B19 a, b, c; };
struct B21 { B20 a, b, c; };
struct B22 { B21 a, b, c; };
struct B23 { B22 a, b, c; };
struct B24 { B23 a, b, c; };

union U24 { int x; B24 b; };
static_assert(!__is_literal_type(B24));
static_assert(!__is_literal_type(U24));
