// [over.match.class.deduct]/1: a member class template in an imported
// module, its implicit guides used here: the class template's and the
// constructors' constraints are checked with the enclosing argument and the
// deduced one each at its level, for guides formed in the module (`M<Y>`)
// and here (`M<Z>`).
//@ std: c++20
//@ expect: run
//@ module: mg=Inputs/member-template-guide-constraint.cppm
import mg;
template <class T, class O> concept DeducesG = requires(T t, O o) { M<Y>::G(t, o); };
template <class T, class O> concept DeducesB = requires(T t, O o) { M<Z>::B(t, o); };
int main() {
  M<Y>::G g{Z(), Y()};
  M<Y>::C c{Z(), Y()};
  M<Z>::C d{Y(), Z(), 'a'};
  M<Z>::C e{R(), Z(), 'a'};
  M<Z>::C f{R(), Z(), 1};
  M<Z>::A a{R(), Z()};
  M<Z>::B b{R(), Z()};
  if (g.k != 2 || c.k != 2 || d.k != 9 || e.k != 3 || f.k != 9 || a.k != 3 || b.k != 3)
    return 1;
  if (!DeducesG<Z, Y> || DeducesG<Y, Y> || !DeducesB<R, Z> || DeducesB<Y, Z>) return 2;
  return in_header() == 4 ? 0 : 3;
}
