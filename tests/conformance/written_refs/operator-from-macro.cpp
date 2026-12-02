// The written-reference table's ranges of operator-function-ids and
// conversion-function-ids whose tokens come from different location
// spaces (spec/ast.md §18.2.1, WP-3866): `operator` spelled by a macro
// and the operator or type after it written in the file (or the other
// way round) give one range in one space, the file characters from the
// invocation through the last token; a name inside a macro body that
// the invocation does not begin and end stays in the body.
//@ std: c++26
//@ written-refs: operator-from-macro.refs
#define OP operator
#define T_ ~
#define EQ ==
#define INT int
#define CALL(x) (x.OP==(x))
#define PTR(T) &T::OP EQ
#define ARG(n) n
struct R { bool operator==(const R&) const = default; operator int() const { return 0; } ~R(); };
struct R2 { bool OP==(const R2&) const = default; };
bool a = R{}.OP==(R{});
bool b = R{}.OP int();
auto c = &R::OP==;
void e(R* r) { r->T_ R(); }
bool f = R{}.operator EQ(R{});
bool g = R{}.operator INT();
bool h = CALL(R{});
auto i = PTR(R);
bool j = R{}.ARG(OP)==(R{});
bool k = R{}.ARG(operator)ARG(==)(R{});
bool l = R{}.OP ARG(==)(R{});
int m = R{}.ARG(OP INT)();
