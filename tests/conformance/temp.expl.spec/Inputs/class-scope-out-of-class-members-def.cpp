#include "class_scope_out_of_class_members.h"

int O<char>::I<int>::nf() { return 3; }
int O<char>::I<int>::sd = 4;
int O<char>::I<int>::sd0;
