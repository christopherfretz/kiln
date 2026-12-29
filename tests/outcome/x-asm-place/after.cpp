#line 1 "unit.cpp"
int first() { int r; asm("" : "=r"(r)); return r; }



int moved() { int r; asm("" : "=r"(r)); return r; }
int lines() { int r; asm("nop\n"
  "nop\n" "nop" : "=r"(r)); return r; }
int changed() { int r; asm("nop" : "=r"(r)); return r; }
int none() { int r = 0; return r; }
