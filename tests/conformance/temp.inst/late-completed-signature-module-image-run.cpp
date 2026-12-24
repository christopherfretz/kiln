// [dcl.init.list]/7 through a module's declaration image: a class template
// specialization that the module named before the template's definition is
// completed where the image names a member of it, before the constexpr function
// that its member declarations call has a body; the lists the module checked
// are not checked again there (WP-5599, spec/modules.md §11.11).
//@ module: late=Inputs/late-completed-signature.cppm
//@ args: -fkiln-bmi-image
//@ skip(clang): kiln-only flags
//@ expect: run
//@ std: c++20
import late;
int main() { return r == 1 && XC::m(nullptr) == 1 && sizeof(*XC{}.p) == 50 ? 0 : 1; }
