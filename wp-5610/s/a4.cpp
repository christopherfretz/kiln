struct I; namespace n { struct M {}; template <class T> I operator+(T, char*) { throw 0; } }
int operator+(n::M, long);
int k = n::M{} + 1;
