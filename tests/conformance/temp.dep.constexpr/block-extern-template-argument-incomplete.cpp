// The block declaration redeclares a nondependent namespace entity. Its
// address and reference arguments require completeness in the definition.
//@ std: c++20
//@ expect: compile-fail
//@ xfail(gcc): defers completeness until the enclosing template is instantiated
//@ diag: 17:20 error "implicit instantiation of undefined template"
//@ diag: 18:21 error "implicit instantiation of undefined template"
//@ diag: 26:30 error "implicit instantiation of undefined template"

template<int *> struct Pointer;
template<int &> struct Reference;

int global;

template<class T> void complete() {
  extern int global;
  Pointer<&global> pointer;
  Reference<global> reference;
}

template<void (*)()> struct FunctionPointer;
void function();

template<class T> void complete_function() {
  extern void function();
  FunctionPointer<&function> pointer;
}
