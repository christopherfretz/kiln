// [expr.new]/23, [except.ctor]/3: in an array new, the list's partial-array
// cleanup ends after the first element of the filler loop (clang
// `EmitNewArrayInitializer`). The temporary of the default argument lives on
// in the full-expression, so a flag switches the cleanup off; kiln clears it
// on the edge that skips the loop too, which clang does not (WP-5995).
struct X { X(); ~X(); };
struct T { T(const X & = X()); ~T(); int v; };
struct A { T t; int x; };
A *f(long n) { return new A[n]{}; }
