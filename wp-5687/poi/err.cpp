template <class T> struct K { typename T::none x; };
int touch(...);
namespace acme { int touch(const K<int>&); struct E { int v; }; }
int n = sizeof(touch(acme::E{}));
