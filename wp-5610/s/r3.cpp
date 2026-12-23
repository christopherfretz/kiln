struct I;
struct M { int v; bool operator!=(long) const; template <class T> I operator==(T*) const { return {}; } };
bool k = M{} != 1;
