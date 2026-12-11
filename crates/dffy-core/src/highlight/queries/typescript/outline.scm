; TypeScript's `#private` class fields, an abstract class's constructor and
; `#private` members, and what only declares: overloads and `declare`.

(class_declaration
  name: (_) @container
  body: (class_body
    (public_field_definition
      name: (private_property_identifier) @name
      value: [(arrow_function) (function_expression)]) @definition.method))

(class_declaration
  name: (_) @container
  body: (class_body
    (public_field_definition name: (private_property_identifier) @name) @definition.field))

(abstract_class_declaration
  name: (_) @container
  body: (class_body [
    (method_definition name: (private_property_identifier) @name) @definition.method
    (public_field_definition name: (private_property_identifier) @name) @definition.field
  ]))

(abstract_class_declaration
  name: (_) @container
  body: (class_body
    (method_definition name: (property_identifier) @name) @definition.method)
  (#eq? @name "constructor"))

(function_signature name: (identifier) @name) @definition.function

(class_declaration
  name: (_) @container
  body: (class_body
    (method_signature
      name: [(property_identifier) (private_property_identifier)] @name) @definition.method))

(abstract_class_declaration
  name: (_) @container
  body: (class_body
    (method_signature
      name: [(property_identifier) (private_property_identifier)] @name) @definition.method))

(ambient_declaration
  (lexical_declaration
    kind: "const"
    (variable_declarator name: (identifier) @name)) @definition.constant)

(ambient_declaration
  (lexical_declaration
    (variable_declarator name: (identifier) @name)) @definition.variable)

(ambient_declaration
  (variable_declaration
    (variable_declarator name: (identifier) @name)) @definition.variable)
