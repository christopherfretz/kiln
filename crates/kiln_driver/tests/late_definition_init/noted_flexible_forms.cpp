// The elements of a flexible array member are noted for themselves.
#define ICE (__builtin_is_constant_evaluated() ? 100 : 0)
struct X { int n; int e[]; };
X a = {1, {2 + ICE, 3}};
X b = {1, {(1.0 / 0.0 > 1) + ICE, 3}};
X c = {1 + ICE, {(1.0 / 0.0 > 1) + ICE, 3}};
const X d = {1, {(1.0 / 0.0 > 1), 3 + ICE}};
int late();
X e = {1, {__builtin_constant_p(late()) ? 1 : 2, 3}};
int late() { return 4; }
union U { int e[]; }; U u = {{(1.0 / 0.0 > 1) + ICE, 4}};
struct XD { double n; double e[]; }; XD h = {1, {1.0 / 0.0, 3}}; const XD i = {1, {1.0 / 0.0, 3 + ICE}};
int main() { return a.e[0] + b.e[0] + c.e[0] + d.e[0] + e.e[0] + u.e[0] + (i.e[0] > 1); }
