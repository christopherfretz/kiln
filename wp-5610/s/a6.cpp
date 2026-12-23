struct I;
struct M { int v; int operator!=(long) const; template <class T> I operator==(T*) const { throw 0; } };
int k = M{} != 1;
