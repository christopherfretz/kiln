struct I; namespace n { struct M {}; template <class T> I f(T, char*) { throw 0; } }
int f(n::M, int);
int k = f(n::M{}, 1);
