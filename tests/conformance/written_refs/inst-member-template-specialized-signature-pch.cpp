// The source link from each generated declaration to the in-class member
// template survives the precompiled prefix, before any member template's
// own specialization has resolved the repeated dependent names.
//@ std: c++20
//@ pch: Inputs/member-specialized-signature.h
//@ written-refs: inst-member-template-specialized-signature-pch.refs
//@ args: -fkiln-written-ref-keys

void use() {
  Member<Input>::params<In2>({}, 0);
  Member<Input>::two<In2>({});
  Member<Input>::trail<In2>();
  Member<Input>::constrained<In2>();
  Generic<Input>::control<In2>({});
  Packed<int, long>::params<In2>(0, 0, {});
}
Signature<In2, short, short> converted = Member<Input>{};
static_assert(noexcept(Member<Input>::exception<In2>()));
static_assert(Member<Input>::with_default<In2>() == sizeof(Signature<In2, short, short>));
