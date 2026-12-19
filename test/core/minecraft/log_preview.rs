use super::*;
use chrono::{FixedOffset, Utc};

#[test]
fn optifine_console_uses_local_time_and_keeps_plain_output() {
    let xml = "JVM ready\n  <log4j:Event logger=\"net.optifine.Log\" \
        timestamp=\"1000\" level=\"INFO\" thread=\"main\">\r\n    <log4j:\
        Message><![CDATA[[OptiFine] (Reflector) Class not present: \
        net.minecraftforge.GuiModList]]></log4j:Message>\r\n  </log4j:\
        Event>\r\n[plain] done\n";
    assert_eq!(
        preview(xml, &FixedOffset::east_opt(8 * 3600).unwrap()),
        "JVM ready\n[08:00:01] [main/INFO] [net.optifine.Log] [OptiFine] \
            (Reflector) Class not present: net.minecraftforge.GuiModList\n\
            [plain] done\n"
    );
}

#[test]
fn message_and_throwable_keep_multiline_text_and_decode_entities_once() {
    let xml = r#"<log4j:Event thread="Render &amp; UI" level="ERROR">
<log4j:Message>Failed &lt;load&gt; &amp; <![CDATA[<content>]]></log4j:Message>
<log4j:Throwable><![CDATA[java.lang.Error
    at Client.run(Client.java:1)
]]></log4j:Throwable>
</log4j:Event>
ordinary text
"#;
    assert_eq!(
        preview(xml, &Utc),
        "[Render & UI/ERROR] Failed <load> & <content>\njava.lang.Error\n    \
            at Client.run(Client.java:1)\nordinary text\n"
    );
}

#[test]
fn bounded_tail_recovers_after_partial_and_bad_events() {
    let xml = "  <log4j:Message><![CDATA[first]]></log4j:Message>\n</log4j:Event>\n\
        <log4j:Event>broken\n<log4j:Event level='WARN'><log4j:\
        Message>second</log4j:Message></log4j:Event>\n<log4j:Event>last";
    assert_eq!(
        preview(xml, &Utc),
        "first\n<log4j:Event>broken\n[WARN] second\n<log4j:Event>last"
    );

    for raw in [
        "text\r\n\tat example\n",
        "<log4j:Event><broken></log4j:Event>",
        "[chat] <log4j:Event>",
    ] {
        assert_eq!(preview(raw, &Utc), raw);
    }
}
