# Two written forms with one value

A dependent alias template-id whose bool argument is written in two ways with one value, C++20, main 074b58d6. clang++ 19 and 22 accept i1, i2 and i4 and name `f<A>` in i8 `_Z1fI1AElPT_`. kiln at level 22 rejects i1, i2 ("call to 'f' is ambiguous") and i4 (return type differs) and names it `_Z1fI1AEN1EILb1ElE4typeEPT_`; kiln at level 19 accepts i1 and i2, rejects i4 and fails to compile i8 (WP-5845). g++ 14 rejects i1, i2 and i4.
