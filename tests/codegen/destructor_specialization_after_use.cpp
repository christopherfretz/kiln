// Clang defers the destructor body at a runtime use. A later explicit
// specialization supplies that body with the used member's inline linkage.
#include "Inputs/destructor-specialization-after-use.h"

void use_specializations() {
  use_scoped();
  use_virtual();
  use_out_of_line();
}

template<class T> struct Pointer {
  ~Pointer() {}
};

void use_pointer(Pointer<int>* p) { p->~Pointer(); }
template<> Pointer<int>::~Pointer() { ++destroyed; }

template<class T> struct Delete {
  ~Delete() {}
};

void use_delete(Delete<int>* p) { delete p; }
template<> Delete<int>::~Delete() { ++destroyed; }

// The first declaration is non-inline; a later pattern definition's
// inline specifier alone does not carry to a used specialization.
template<class T> struct LaterInline {
  ~LaterInline();
};

template<class T> inline LaterInline<T>::~LaterInline() {}
void use_later_inline() { LaterInline<int> l; }
template<> LaterInline<int>::~LaterInline() { ++destroyed; }
