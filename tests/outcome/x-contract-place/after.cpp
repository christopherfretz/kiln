#line 1 "unit.cpp"
int first(int a) { contract_assert(a > 0); return a; }
int column(int a) {   contract_assert(a > 0); return a; }



int moved(int a) { contract_assert(a > 0); return a; }
int changed(int a) { contract_assert(a > 1); return a; }
