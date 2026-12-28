// [temp.spec.general], GNU variable attributes: a specialization of a
// variable template has the attributes of the first declaration of its
// pattern; that of a member variable template also those of the definition.
// spec/sema-templates.md "Attributes of a specialization" (WP-5800).
// The same from a named module; the objects are placed so.
//@ expect: run
//@ std: c++20
//@ module: template_redecl_vars=Inputs/template-redecl-vars.cppm
//@ stdout: 0 2
import template_redecl_vars;
#include "Inputs/template-redecl-vars-use.h"
extern "C" int printf(const char *, ...);
int main() {
  unsigned long bits = 0;
  int over[] = {0, 7, 12, 13, 14, 15, 17};
  for (int i : over)
    bits |= reinterpret_cast<unsigned long>(uses[i]) % 64;
  printf("%lu %d\n", bits, tls());
}
