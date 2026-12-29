struct Row { int head; int cell[4]; };
unsigned long use(int i) { return __builtin_offsetof(Row, cell[i]); }
