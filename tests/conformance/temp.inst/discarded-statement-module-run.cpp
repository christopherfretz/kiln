// [stmt.if]/2, [class.mfct]/1 (WP-5852): discarded statements of a module's
// interface. A member function of a local class there is not inline, so the
// module defines it, and with it what it names, although the statement is
// discarded: the program links. A generic lambda that nothing calls starts
// nothing, and an importer's instantiation starts what the kept branch names.
//@ expect: run
//@ std: c++20
//@ module: discarded_statement=Inputs/discarded-statement.cppm
//@ xfail(clang): clang 19 and 22 leave X<0>::m undefined, as GCC 16.1
import discarded_statement;
int main() {
  int sum = local_class() + never_called() + depends<char>();
  return sum != 2 || (started & ~1) != 1 << 2;
}
