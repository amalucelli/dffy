; JavaScript's `#private` class fields: a method when they hold a function,
; else a field.

(class_declaration
  name: (_) @container
  body: (class_body
    (field_definition
      property: (private_property_identifier) @name
      value: [(arrow_function) (function_expression)]) @definition.method))

(class_declaration
  name: (_) @container
  body: (class_body
    (field_definition property: (private_property_identifier) @name) @definition.field))
