"""Small deterministic ACP agent. Never contacts a provider."""
import json, sys, os

def send(**fields):
    print(json.dumps(dict(jsonrpc="2.0", **fields)), flush=True)

def chunk(text):
    send(method="session/update",params=dict(sessionId=session,update=dict(sessionUpdate="agent_message_chunk",content=dict(type="text",text=text))))

session=str(os.getpid())
turn=0
for line in sys.stdin:
    msg=json.loads(line)
    method=msg.get("method")
    params=msg.get("params", {})
    key=msg.get("id")
    if method=="initialize":
        assert isinstance(key,int)
        print("diagnostic text",flush=True)
        send(id=key,result=dict(protocolVersion=1,agentCapabilities=dict(loadSession=True),authMethods=[]))
    elif method=="session/new":
        send(id=key,result=dict(sessionId=session,configOptions=[
            dict(id="effort",category="thought_level",name="Effort",type="select",currentValue="low",
                 options=[dict(value="low",name="Low"),dict(value="high",name="High")])],
            modes=dict(currentModeId="read",availableModes=[dict(id="read",name="Read"),dict(id="edit",name="Edit")])))
    elif method=="session/set_mode":
        send(id=key,result={})
    elif method=="session/set_config_option":
        send(id=key,result=dict(configOptions=[dict(id="effort",category="thought_level",name="Effort",
             type="select",currentValue=params["value"],options=[dict(value="low",name="Low"),dict(value="high",name="High")])]))
    elif method=="session/load":
        session=params["sessionId"]
        if session=="gone":
            send(id=key,error=dict(code=-32602,message="missing"))
        else:
            chunk("Restored")
            send(id=key,result={})
    elif method=="session/prompt":
        assert params["sessionId"]==session
        turn+=1
        pending=key
        text=params["prompt"][0]["text"]
        if text=="permission":
            send(method="session/request_permission",id=77,params=dict(sessionId=session,toolCall=dict(toolCallId="id",title="Test permission"),options=[dict(optionId="once",name="Once",kind="allow_once"),dict(optionId="no",name="Decline",kind="reject_once")]))
        elif text=="tools":
            for update in [
                dict(sessionUpdate="tool_call",toolCallId="t1",title="Review file",kind="read",status="in_progress",rawInput={"path":"sample.txt"}),
                dict(sessionUpdate="tool_call",toolCallId="t2",title="Update file",kind="edit",status="completed"),
                dict(sessionUpdate="tool_call_update",toolCallId="t1",status="completed",content=[dict(type="content",content=dict(type="text",text="Ready to review."))])]:
                send(method="session/update",params=dict(sessionId=session,update=update))
            chunk("Review complete.")
            send(id=key,result=dict(stopReason="end_turn"))
        elif text!="wait":
            chunk("Response ")
            chunk(str(turn))
            send(id=key,result=dict(stopReason="end_turn"))
    elif method=="session/cancel":
        send(id=pending,result=dict(stopReason="cancelled"))
    elif key==77:
        chunk(msg["result"]["outcome"]["optionId"])
        send(id=pending,result=dict(stopReason="end_turn"))
