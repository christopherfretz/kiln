struct Row { int head; short cell[4]; };
unsigned long use(int i) { return __builtin_offsetof(Row, cell[i]); }
