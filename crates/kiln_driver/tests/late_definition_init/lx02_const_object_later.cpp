struct P{double x;}; extern const double a; const P p{a}; const double a=3.5; double k=p.x*2; int main(){return (int)k;}
