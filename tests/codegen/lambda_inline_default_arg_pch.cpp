//@ pch: Inputs/lambda_inline_default_arg_pch.h
// The int specialization uses its default in the prefix. The long
// specialization uses its default after the snapshot is restored.
int use() { return before_pch() + pch_default(2L); }
