// A failed evaluation is kept from the declaration for a variable of a class
// with a constexpr destructor (clang `Sema::FinalizeVarWithDestructor`), but
// an initializer list is folded element by element at the end of the block.
constexpr double lb();
struct L { double v; constexpr L(double x) : v(x) {} };
struct A { double v; constexpr ~A() {} };
struct D { double v; constexpr D(double x) : v(x) {} constexpr ~D() {} };
struct M { L x; constexpr ~M() {} };
struct N { A x; int k; };
struct P { D x; };
extern "C++" {
L plain(lb());
D ctor(lb());
D array[2] = {1.0, lb()};
D array_of_prvalues[2] = {D(1.0), D(lb())};
A list{lb()};
A list_array[2]{{lb()}, {1}};
A prvalue = A{lb()};
M member{lb()};
N nested{{lb()}, 1};
N nested_prvalue{A{lb()}, 1};
P destroyed_member{lb()};
constexpr double lb() { return 5; }
}
int main() {
  return int(plain.v + ctor.v + array[1].v + array_of_prvalues[1].v + list.v + list_array[0].v + prvalue.v +
             member.x.v + nested.x.v + nested_prvalue.x.v + destroyed_member.x.v);
}
