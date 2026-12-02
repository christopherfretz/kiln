// Default template arguments use their namespace's numbering context.
namespace N {
template<class T = decltype([] { return 8; })>
int f() { return T{}(); }
}
int use() { return N::f<>(); }
