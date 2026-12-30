use super::*;

#[test]
fn an_objects_children_are_read_from_its_description() {
    let xml = r#"<!DOCTYPE node PUBLIC "-//x" "y">
<node>
  <interface name="org.freedesktop.DBus.Introspectable"/>
  <node name="1_42"/>
  <node name='1_7'/>
</node>"#;
    assert_eq!(child_nodes(xml), ["1_42", "1_7"]);
    assert!(child_nodes("<node></node>").is_empty());
}
