//@ expect: run
//@ std: c++20
//@ header-unit: "Inputs/var-template-named-then-used.h"
// WP-5674 (WP-5898): [temp.inst]/7: a variable template specialization named
// in an unevaluated operand before its template's definition, whose first use
// that requires the definition is in the importer of a header unit.
import "Inputs/var-template-named-then-used.h";
int main() {
  return M::plain<D>.id == 7 && M::value<D>.id == 7 && declared<D>.id == 7 ? 0 : 1;
}
